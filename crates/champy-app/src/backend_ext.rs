use champy_core::model::{GeoDatabasePreset, Profile};
use champy_core::security::{compare_semver, parse_sha256sums};
use champy_core::xray_config::build_probe_config;
use champy_win::hash::sha256_file_hex;
use champy_win::process::XrayProcess;
use std::collections::VecDeque;
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const UPDATE_API_URL: &str = "https://api.github.com/repos/dizofdx/champy_pc/releases/latest";
const MAX_API_BYTES: usize = 256 * 1024;
const SPEEDTEST_BYTES: u64 = 8_000_000;
const SPEEDTEST_URL: &str = "https://speed.cloudflare.com/__down?bytes=8000000";

#[derive(Debug, Clone)]
pub struct AppUpdateInfo {
    pub tag_name: String,
    pub changelog: String,
    pub html_url: String,
    pub setup_url: Option<String>,
    pub setup_name: Option<String>,
    pub portable_url: Option<String>,
    pub portable_name: Option<String>,
    pub sums_url: Option<String>,
}

pub fn is_portable_mode() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("portable").exists()))
        .unwrap_or(false)
}

pub async fn check_app_update() -> Result<Option<AppUpdateInfo>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("champy_pc/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;
    let mut resp = client
        .get(UPDATE_API_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Ошибка проверки обновлений: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API вернул HTTP {}", resp.status()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Ошибка чтения ответа: {e}"))? {
        if bytes.len().saturating_add(chunk.len()) > MAX_API_BYTES {
            return Err("Ответ GitHub API превышает лимит 256 КБ".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    let v: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("Некорректный JSON ответа: {e}"))?;
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "В ответе отсутствует tag_name".to_string())?
        .to_string();
    let current = env!("CARGO_PKG_VERSION");
    if compare_semver(current, &tag) != std::cmp::Ordering::Less {
        return Ok(None);
    }
    let mut setup_url = None;
    let mut setup_name = None;
    let mut portable_url = None;
    let mut portable_name = None;
    let mut sums_url = None;

    if let Some(assets) = v.get("assets").and_then(|x| x.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let dl = a.get("browser_download_url").and_then(|x| x.as_str()).unwrap_or("");
            if !dl.starts_with("https://") {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if lower.ends_with("-setup.exe") {
                setup_url = Some(dl.to_string());
                setup_name = Some(name.to_string());
            } else if lower.ends_with("-portable.zip") {
                portable_url = Some(dl.to_string());
                portable_name = Some(name.to_string());
            } else if name.eq_ignore_ascii_case("SHA256SUMS.txt") {
                sums_url = Some(dl.to_string());
            }
        }
    }

    Ok(Some(AppUpdateInfo {
        tag_name: tag,
        changelog: v.get("body").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        html_url: v
            .get("html_url")
            .and_then(|x| x.as_str())
            .unwrap_or("https://github.com/dizofdx/champy_pc/releases")
            .to_string(),
        setup_url,
        setup_name,
        portable_url,
        portable_name,
        sums_url,
    }))
}

/// Downloads the matching release asset, strictly verifies SHA-256 against `SHA256SUMS.txt`,
/// and either launches the Setup installer or writes a safe PowerShell swap helper for Portable mode.
pub async fn download_and_prepare_update(info: &AppUpdateInfo) -> Result<String, String> {
    let portable = is_portable_mode();
    let (asset_url, asset_name) = if portable {
        (
            info.portable_url.as_deref().ok_or("В релизе нет portable.zip")?,
            info.portable_name.as_deref().ok_or("Отсутствует имя portable.zip")?,
        )
    } else {
        (
            info.setup_url.as_deref().ok_or("В релизе нет setup.exe")?,
            info.setup_name.as_deref().ok_or("Отсутствует имя setup.exe")?,
        )
    };
    let sums_url = info
        .sums_url
        .as_deref()
        .ok_or("В релизе отсутствует SHA256SUMS.txt — установка отменена ради безопасности")?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent(format!("champy_pc/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;

    let sums_text = client
        .get(sums_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка загрузки SHA256SUMS.txt: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Ошибка чтения SHA256SUMS.txt: {e}"))?;
    let expected = parse_sha256sums(&sums_text, asset_name)
        .ok_or_else(|| format!("Хэш для {asset_name} не найден в SHA256SUMS.txt"))?;

    let dl_dir = std::env::temp_dir().join("champy_pc_update");
    let _ = std::fs::create_dir_all(&dl_dir);
    let safe_name = Path::new(asset_name)
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Некорректное имя файла обновления")?;
    let dst = dl_dir.join(safe_name);

    let mut resp = client
        .get(asset_url)
        .send()
        .await
        .map_err(|e| format!("Ошибка загрузки {safe_name}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Сервер вернул HTTP {} при загрузке обновления", resp.status()));
    }
    let mut data = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Ошибка чтения {safe_name}: {e}"))? {
        if data.len().saturating_add(chunk.len()) > 120 * 1024 * 1024 {
            return Err("Размер файла обновления превышает лимит 120 МБ".to_string());
        }
        data.extend_from_slice(&chunk);
    }
    std::fs::write(&dst, &data).map_err(|e| format!("Не удалось сохранить обновление: {e}"))?;

    let actual = sha256_file_hex(&dst)?;
    if !actual.eq_ignore_ascii_case(&expected) {
        let _ = std::fs::remove_file(&dst);
        return Err("SHA-256 файла обновления не совпал с SHA256SUMS.txt!".to_string());
    }

    if portable {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let exe_dir = exe.parent().ok_or("no exe parent")?;
        let ps1 = dl_dir.join("apply-portable-update.ps1");
        let script = format!(
            "$pidToWait = {}\nwhile (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 300 }}\n$ext = Join-Path '{}' 'extracted'\nif (Test-Path $ext) {{ Remove-Item -Recurse -Force $ext }}\nExpand-Archive -Path '{}' -DestinationPath $ext -Force\nCopy-Item -Path (Join-Path $ext '*') -Destination '{}' -Recurse -Force\nStart-Process -FilePath '{}'\n",
            std::process::id(),
            dl_dir.to_string_lossy().replace('\'', "''"),
            dst.to_string_lossy().replace('\'', "''"),
            exe_dir.to_string_lossy().replace('\'', "''"),
            exe.to_string_lossy().replace('\'', "''"),
        );
        std::fs::write(&ps1, script).map_err(|e| format!("write ps1: {e}"))?;
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
            .arg(&ps1)
            .spawn();
        Ok("Portable-обновление проверено (SHA-256 OK). Закройте приложение — оно перезапустится автоматически.".to_string())
    } else {
        let _ = std::process::Command::new(&dst).spawn();
        Ok("Установщик проверен (SHA-256 OK) и запущен. Завершите установку.".to_string())
    }
}

/// Downloads `geoip.dat` & `geosite.dat` (+ optional `.sha256sum`) into temp files,
/// verifies checksums when available, atomically swaps them into `asset_dir`, and updates
/// `asset-hashes.json` (UTF-8 without BOM).
pub async fn update_geodata_files(asset_dir: &Path, preset: GeoDatabasePreset) -> Result<(u64, u64), String> {
    let (geoip_url, geosite_url, geoip_sum_url, geosite_sum_url) = preset.urls();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .user_agent(format!("champy_pc/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;

    let mut sizes = (0u64, 0u64);
    let mut hashes = (String::new(), String::new());

    for (idx, (name, url, sum_url)) in [
        ("geoip.dat", geoip_url, geoip_sum_url),
        ("geosite.dat", geosite_url, geosite_sum_url),
    ]
    .into_iter()
    .enumerate()
    {
        let tmp = asset_dir.join(format!("{name}.tmp-{}", uuid::Uuid::new_v4().simple()));
        let mut resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Ошибка загрузки {name}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("{name}: HTTP {}", resp.status()));
        }
        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| format!("{name} chunk: {e}"))? {
            if buf.len().saturating_add(chunk.len()) > champy_core::geodata::MAX_GEODATA_DOWNLOAD_BYTES {
                return Err(format!("{name} превышает лимит 64 МБ"));
            }
            buf.extend_from_slice(&chunk);
        }
        if buf.len() < 4096 {
            return Err(format!("{name} подозрительно мал ({} байт)", buf.len()));
        }
        std::fs::write(&tmp, &buf).map_err(|e| format!("write {name}: {e}"))?;
        let actual_hash = sha256_file_hex(&tmp)?;

        if let Some(su) = sum_url {
            if let Ok(sr) = client.get(su).send().await {
                if sr.status().is_success() {
                    if let Ok(stxt) = sr.text().await {
                        if let Some(expected) = parse_sha256sums(&stxt, name) {
                            if !actual_hash.eq_ignore_ascii_case(&expected) {
                                let _ = std::fs::remove_file(&tmp);
                                return Err(format!("{name}: SHA-256 не совпал!"));
                            }
                        }
                    }
                }
            }
        }

        let target = asset_dir.join(name);
        if std::fs::rename(&tmp, &target).is_err() {
            let _ = std::fs::remove_file(&target);
            std::fs::rename(&tmp, &target).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("Не удалось заменить {name}: {e}")
            })?;
        }

        if idx == 0 {
            sizes.0 = buf.len() as u64;
            hashes.0 = actual_hash;
        } else {
            sizes.1 = buf.len() as u64;
            hashes.1 = actual_hash;
        }
    }

    // Update asset-hashes.json strictly in UTF-8 without BOM
    let manifest_path = asset_dir.join("asset-hashes.json");
    if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
        let clean = raw.trim_start_matches('\u{FEFF}').trim();
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(clean) {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("geoip_sha256".to_string(), serde_json::json!(hashes.0));
                obj.insert("geosite_sha256".to_string(), serde_json::json!(hashes.1));
            }
            if let Ok(out) = serde_json::to_string_pretty(&v) {
                let _ = std::fs::write(&manifest_path, out);
            }
        }
    }

    Ok(sizes)
}

pub fn geodata_sizes(asset_dir: &Path) -> (u64, u64) {
    let g1 = std::fs::metadata(asset_dir.join("geoip.dat")).map(|m| m.len()).unwrap_or(0);
    let g2 = std::fs::metadata(asset_dir.join("geosite.dat")).map(|m| m.len()).unwrap_or(0);
    (g1, g2)
}

/// Runs a lightweight bounded (8 MB, 15s timeout, cancellable) download speedtest through
/// either the active loopback proxy port or a dedicated temporary Xray probe process.
pub async fn run_node_speedtest(
    asset_dir: &Path,
    data_dir: &Path,
    profile: &Profile,
    active_http_port: Option<u16>,
    cancel: Arc<AtomicBool>,
) -> Result<f64, String> {
    let mut temp_proc: Option<XrayProcess> = None;
    let mut temp_cfg: Option<std::path::PathBuf> = None;

    let http_port = if let Some(p) = active_http_port {
        p
    } else {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .ok()
            .and_then(|l| l.local_addr().ok())
            .map(|a| a.port())
            .ok_or("Не удалось выделить локальный порт для теста скорости")?;
        let xray_exe = asset_dir.join("xray.exe");
        if !xray_exe.exists() {
            return Err("xray.exe не найден".to_string());
        }
        let cfg_json = build_probe_config(&[("speed".to_string(), port, profile)])
            .map_err(|e| format!("Ошибка конфига probe: {e}"))?;
        let cfg_path = data_dir.join(format!("speed-{}.json", uuid::Uuid::new_v4().simple()));
        std::fs::write(&cfg_path, cfg_json).map_err(|e| format!("write speed cfg: {e}"))?;
        let dummy_logs = Arc::new(Mutex::new(VecDeque::new()));
        let proc = XrayProcess::spawn(&xray_exe, &cfg_path, asset_dir, 0, dummy_logs)?;
        temp_proc = Some(proc);
        temp_cfg = Some(cfg_path);
        tokio::time::sleep(Duration::from_millis(450)).await;
        port
    };

    let dl_fut = async {
        if cancel.load(Ordering::Relaxed) {
            return Err("Тест скорости отменён".to_string());
        }
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{http_port}"))
            .map_err(|e| format!("proxy: {e}"))?;
        let client = reqwest::Client::builder()
            .proxy(proxy)
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("client: {e}"))?;
        let mut resp = client
            .get(SPEEDTEST_URL)
            .send()
            .await
            .map_err(|e| format!("Ошибка теста скорости: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Сервер теста скорости вернул HTTP {}", resp.status()));
        }
        let started = Instant::now();
        let mut total: u64 = 0;
        while let Some(chunk) = resp.chunk().await.map_err(|e| format!("Ошибка чтения потока: {e}"))? {
            if cancel.load(Ordering::Relaxed) {
                return Err("Тест скорости отменён".to_string());
            }
            total = total.saturating_add(chunk.len() as u64);
            if total >= SPEEDTEST_BYTES || started.elapsed() >= Duration::from_secs(15) {
                break;
            }
        }
        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let mbps = (total as f64 * 8.0) / elapsed / 1_000_000.0;
        Ok(mbps)
    };
    tokio::pin!(dl_fut);
    let result = loop {
        tokio::select! {
            res = &mut dl_fut => break res,
            _ = tokio::time::sleep(Duration::from_millis(80)) => {
                if cancel.load(Ordering::Relaxed) {
                    break Err("Тест скорости отменён".to_string());
                }
            }
        }
    };

    if let Some(mut p) = temp_proc {
        p.stop_graceful(Duration::from_millis(800));
    }
    if let Some(c) = temp_cfg {
        let _ = std::fs::remove_file(c);
    }
    result
}
