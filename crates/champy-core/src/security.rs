use crate::link_utils::decode_uri_component;
use crate::model::{AppSettings, Profile, ProfileType, Subscription};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use regex::Regex;
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::sync::OnceLock;
use url::Url;

pub const BACKUP_MAGIC: &[u8; 8] = b"CHMPBKP1";
pub const MAX_BACKUP_FILE_BYTES: usize = 4 * 1024 * 1024;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;

/// Sanitizes log lines before copying or exporting to `.txt` so no subscription URLs,
/// proxy share links, HWIDs, device IDs, bearer tokens, or UUID keys leak out.
pub fn sanitize_log_line(line: &str) -> String {
    static RE_PROXY_URI: OnceLock<Regex> = OnceLock::new();
    static RE_HEADER_VAL: OnceLock<Regex> = OnceLock::new();
    static RE_URL: OnceLock<Regex> = OnceLock::new();
    static RE_UUID: OnceLock<Regex> = OnceLock::new();
    static RE_QUERY_SECRET: OnceLock<Regex> = OnceLock::new();

    let re_proxy = RE_PROXY_URI.get_or_init(|| {
        Regex::new(r"(?i)\b(?:vless|vmess|trojan|ss|hy2|hysteria2|wireguard|wg)://[^\s'<>\]\)]+")
            .expect("proxy regex")
    });
    let re_hdr = RE_HEADER_VAL.get_or_init(|| {
        Regex::new(r"(?i)\b(x-hwid|x-device-id|x-user-id|authorization|cookie|set-cookie|token|api[-_]?key|password|secret)\s*[:=]\s*([^\s,;&'\x22]+)")
            .expect("header regex")
    });
    let re_url = RE_URL.get_or_init(|| {
        Regex::new(r"(?i)https?://[^\s'<>\]\)]+").expect("url regex")
    });
    let re_uuid = RE_UUID.get_or_init(|| {
        Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
            .expect("uuid regex")
    });
    let re_q = RE_QUERY_SECRET.get_or_init(|| {
        Regex::new(r"(?i)([?&](?:token|key|auth|pbk|sid|password|secret)=)[^&\s]+")
            .expect("query regex")
    });

    let s = re_proxy.replace_all(line, "[REDACTED_PROXY_LINK]");
    let s = re_hdr.replace_all(&s, "${1}=[REDACTED]");
    let s = re_url.replace_all(&s, |caps: &regex::Captures| {
        let full = &caps[0];
        if let Ok(u) = Url::parse(full) {
            if let Some(host) = u.host_str() {
                if u.path().len() > 1 || u.query().is_some() {
                    return format!("{}://{host}/[REDACTED]", u.scheme());
                }
            }
        }
        "[REDACTED_URL]".to_string()
    });
    let s = re_q.replace_all(&s, "${1}[REDACTED]");
    re_uuid.replace_all(&s, "[REDACTED_UUID]").into_owned()
}

/// Compares two SemVer strings (`0.1.0` vs `v0.2.0`), ignoring optional leading `v`
/// and prerelease suffixes cleanly.
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let parse = |raw: &str| -> (u64, u64, u64) {
        let clean = raw.trim().trim_start_matches(['v', 'V']);
        let core = clean.split(['-', '+']).next().unwrap_or(clean);
        let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    };
    parse(a).cmp(&parse(b))
}

/// Extracts the lowercase 64-hex SHA-256 digest for `filename` from a standard `SHA256SUMS.txt`.
pub fn parse_sha256sums(body: &str, filename: &str) -> Option<String> {
    let target = filename.trim();
    for line in body.lines() {
        let t = line.trim().trim_start_matches('\u{FEFF}');
        if t.is_empty() {
            continue;
        }
        let mut parts = t.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(target)
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    SubscriptionUrl(String),
    RawProfileLinks(String),
    ThemePreset(String),
}

/// Classifies clipboard text or CLI URI arguments without silently importing them.
pub fn classify_import_uri(raw: &str) -> Option<ImportKind> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 * 1024 {
        return None;
    }
    if trimmed.starts_with(crate::model::ThemePresetV1::PREFIX) {
        return Some(ImportKind::ThemePreset(trimmed.to_string()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("champy://") {
        // Support `champy://import?url=<encoded>` and `champy://<nested-uri>`
        if let Ok(u) = Url::parse(trimmed) {
            if let Some((_, val)) = u.query_pairs().find(|(k, _)| k.eq_ignore_ascii_case("url") || k.eq_ignore_ascii_case("link")) {
                let inner = decode_uri_component(&val);
                return classify_import_uri(&inner);
            }
            let rest = trimmed["champy://".len()..].trim_start_matches('/');
            if !rest.is_empty() {
                return classify_import_uri(&decode_uri_component(rest));
            }
        }
        return None;
    }
    if [
        "vless://",
        "vmess://",
        "trojan://",
        "ss://",
        "hy2://",
        "hysteria2://",
        "wireguard://",
        "wg://",
        "socks://",
        "socks5://",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
    {
        return Some(ImportKind::RawProfileLinks(trimmed.to_string()));
    }
    if lower.starts_with("https://") && !trimmed.contains(char::is_whitespace) {
        if Url::parse(trimmed).is_ok() {
            return Some(ImportKind::SubscriptionUrl(trimmed.to_string()));
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupPayloadV1 {
    pub schema_version: u8,
    pub exported_at_ms: i64,
    pub settings: AppSettings,
    pub subscriptions: Vec<Subscription>,
    pub standalone_profiles: Vec<Profile>,
}

impl Default for BackupPayloadV1 {
    fn default() -> Self {
        Self {
            schema_version: 1,
            exported_at_ms: 0,
            settings: AppSettings::default(),
            subscriptions: Vec::new(),
            standalone_profiles: Vec::new(),
        }
    }
}

fn derive_backup_key(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = Params::new(14, 8, 1, 32).map_err(|e| format!("scrypt params: {e}"))?;
    let mut key = [0u8; 32];
    scrypt(password.as_bytes(), salt, &params, &mut key)
        .map_err(|e| format!("scrypt derive: {e}"))?;
    Ok(key)
}

/// Encrypts a backup payload using `scrypt` (N=2^14, r=8, p=1) + `XChaCha20-Poly1305`
/// with a fresh random 16-byte salt and 24-byte nonce.
pub fn encrypt_backup(payload: &BackupPayloadV1, password: &str) -> Result<Vec<u8>, String> {
    if password.chars().count() < 6 {
        return Err("Пароль бэкапа должен содержать минимум 6 символов".to_string());
    }
    let json = serde_json::to_vec(payload).map_err(|e| format!("serialize backup: {e}"))?;
    if json.len() > MAX_BACKUP_FILE_BYTES {
        return Err("Размер бэкапа превышает лимит 4 МБ".to_string());
    }
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut salt).map_err(|e| format!("rng salt: {e}"))?;
    getrandom::getrandom(&mut nonce_bytes).map_err(|e| format!("rng nonce: {e}"))?;

    let key = derive_backup_key(password, &salt)?;
    let cipher = XChaCha20Poly1305::new((&key).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, json.as_ref())
        .map_err(|_| "Ошибка шифрования бэкапа".to_string())?;

    let mut out = Vec::with_capacity(BACKUP_MAGIC.len() + SALT_LEN + NONCE_LEN + ct.len());
    out.extend_from_slice(BACKUP_MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypts and validates a `CHMPBKP1` password-encrypted backup file.
pub fn decrypt_backup(blob: &[u8], password: &str) -> Result<BackupPayloadV1, String> {
    let hdr_len = BACKUP_MAGIC.len() + SALT_LEN + NONCE_LEN;
    if blob.len() > MAX_BACKUP_FILE_BYTES + hdr_len + 64 {
        return Err("Файл бэкапа превышает допустимый размер".to_string());
    }
    if blob.len() <= hdr_len || &blob[..BACKUP_MAGIC.len()] != BACKUP_MAGIC {
        return Err("Некорректный формат файла бэкапа".to_string());
    }
    let salt = &blob[BACKUP_MAGIC.len()..BACKUP_MAGIC.len() + SALT_LEN];
    let nonce_bytes = &blob[BACKUP_MAGIC.len() + SALT_LEN..hdr_len];
    let ct = &blob[hdr_len..];

    let key = derive_backup_key(password, salt)?;
    let cipher = XChaCha20Poly1305::new((&key).into());
    let pt = cipher
        .decrypt(XNonce::from_slice(nonce_bytes), ct)
        .map_err(|_| "Неверный пароль или повреждённый файл бэкапа".to_string())?;
    let payload: BackupPayloadV1 =
        serde_json::from_slice(&pt).map_err(|e| format!("Некорректный JSON бэкапа: {e}"))?;
    if payload.schema_version != 1 {
        return Err(format!("Неподдерживаемая версия бэкапа: {}", payload.schema_version));
    }
    Ok(payload)
}

/// Builds a shareable URI string for a single (non-balancer) profile for QR code / copy link.
pub fn profile_to_share_link(p: &Profile) -> Option<String> {
    let remark_enc = encode_component(&p.remarks);
    let host = if p.server.contains(':') && !p.server.starts_with('[') {
        format!("[{}]", p.server)
    } else {
        p.server.clone()
    };
    match p.profile_type {
        ProfileType::Vless => {
            let mut u = Url::parse(&format!("vless://{}@{host}:{}", p.password, p.server_port)).ok()?;
            {
                let mut q = u.query_pairs_mut();
                q.append_pair("type", if p.network.is_empty() { "tcp" } else { &p.network });
                if !p.security.is_empty() {
                    q.append_pair("security", &p.security);
                }
                if !p.sni.is_empty() {
                    q.append_pair("sni", &p.sni);
                }
                if !p.fingerprint.is_empty() {
                    q.append_pair("fp", &p.fingerprint);
                }
                if !p.public_key.is_empty() {
                    q.append_pair("pbk", &p.public_key);
                }
                if !p.short_id.is_empty() {
                    q.append_pair("sid", &p.short_id);
                }
                if !p.flow.is_empty() {
                    q.append_pair("flow", &p.flow);
                }
                if !p.path.is_empty() {
                    q.append_pair("path", &p.path);
                }
                if !p.host.is_empty() {
                    q.append_pair("host", &p.host);
                }
                if !p.service_name.is_empty() {
                    q.append_pair("serviceName", &p.service_name);
                }
                if !p.alpn.is_empty() {
                    q.append_pair("alpn", &p.alpn);
                }
                if p.allow_insecure {
                    q.append_pair("allowInsecure", "1");
                }
            }
            u.set_fragment(if remark_enc.is_empty() { None } else { Some(&p.remarks) });
            Some(u.to_string())
        }
        ProfileType::Vmess => {
            let obj = serde_json::json!({
                "v": "2",
                "ps": p.remarks,
                "add": p.server,
                "port": p.server_port.to_string(),
                "id": p.password,
                "aid": "0",
                "scy": if p.method.is_empty() { "auto" } else { &p.method },
                "net": if p.network.is_empty() { "tcp" } else { &p.network },
                "type": p.header_type,
                "host": p.host,
                "path": p.path,
                "tls": if p.security.eq_ignore_ascii_case("tls") { "tls" } else { "" },
                "sni": p.sni,
                "alpn": p.alpn,
                "fp": p.fingerprint
            });
            let json = serde_json::to_vec(&obj).ok()?;
            Some(format!("vmess://{}", base64::engine::general_purpose::STANDARD.encode(json)))
        }
        ProfileType::Trojan => {
            let mut u = Url::parse(&format!("trojan://{}@{host}:{}", encode_component(&p.password), p.server_port)).ok()?;
            {
                let mut q = u.query_pairs_mut();
                if !p.network.is_empty() {
                    q.append_pair("type", &p.network);
                }
                if !p.security.is_empty() {
                    q.append_pair("security", &p.security);
                }
                if !p.sni.is_empty() {
                    q.append_pair("sni", &p.sni);
                }
                if !p.fingerprint.is_empty() {
                    q.append_pair("fp", &p.fingerprint);
                }
                if !p.path.is_empty() {
                    q.append_pair("path", &p.path);
                }
                if !p.host.is_empty() {
                    q.append_pair("host", &p.host);
                }
                if p.allow_insecure {
                    q.append_pair("allowInsecure", "1");
                }
            }
            u.set_fragment(if p.remarks.is_empty() { None } else { Some(&p.remarks) });
            Some(u.to_string())
        }
        ProfileType::Shadowsocks => {
            let userinfo = URL_SAFE_NO_PAD.encode(format!("{}:{}", p.method, p.password));
            Some(format!("ss://{userinfo}@{host}:{}#{remark_enc}", p.server_port))
        }
        ProfileType::Hysteria2 => {
            let mut u = Url::parse(&format!("hy2://{}@{host}:{}", encode_component(&p.password), p.server_port)).ok()?;
            {
                let mut q = u.query_pairs_mut();
                if !p.sni.is_empty() {
                    q.append_pair("sni", &p.sni);
                }
                if p.allow_insecure {
                    q.append_pair("insecure", "1");
                }
                if !p.obfs_password.is_empty() {
                    q.append_pair("obfs", "salamander");
                    q.append_pair("obfs-password", &p.obfs_password);
                }
                if !p.port_hopping.is_empty() {
                    q.append_pair("mport", &p.port_hopping);
                }
            }
            u.set_fragment(if p.remarks.is_empty() { None } else { Some(&p.remarks) });
            Some(u.to_string())
        }
        ProfileType::Wireguard => {
            let mut u = Url::parse(&format!("wg://{}@{host}:{}", encode_component(&p.wg_secret_key), p.server_port)).ok()?;
            {
                let mut q = u.query_pairs_mut();
                if !p.public_key.is_empty() {
                    q.append_pair("publickey", &p.public_key);
                }
                if !p.wg_local_address.is_empty() {
                    q.append_pair("address", &p.wg_local_address);
                }
                if p.wg_mtu > 0 {
                    q.append_pair("mtu", &p.wg_mtu.to_string());
                }
            }
            u.set_fragment(if p.remarks.is_empty() { None } else { Some(&p.remarks) });
            Some(u.to_string())
        }
        ProfileType::Socks => Some(format!("socks5://{host}:{}#{remark_enc}", p.server_port)),
        ProfileType::Http => Some(format!("http://{host}:{}#{remark_enc}", p.server_port)),
        ProfileType::Balancer | ProfileType::Naive => None,
    }
}

fn encode_component(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Renders a QR code matrix to crisp RGBA pixels (with quiet zone).
pub fn render_qr_rgba(data: &str, module_px: usize) -> Result<(usize, Vec<u8>), String> {
    use qrcode::{Color, QrCode};
    let code = QrCode::new(data.as_bytes()).map_err(|e| format!("QR encode error: {e}"))?;
    let quiet = 4usize;
    let w_mod = code.width();
    let total_mod = w_mod + quiet * 2;
    let side = total_mod * module_px;
    let mut rgba = vec![255u8; side * side * 4];
    for y in 0..w_mod {
        for x in 0..w_mod {
            if code[(x, y)] == Color::Dark {
                for dy in 0..module_px {
                    for dx in 0..module_px {
                        let px = (x + quiet) * module_px + dx;
                        let py = (y + quiet) * module_px + dy;
                        let idx = (py * side + px) * 4;
                        rgba[idx] = 0x12;
                        rgba[idx + 1] = 0x14;
                        rgba[idx + 2] = 0x12;
                        rgba[idx + 3] = 255;
                    }
                }
            }
        }
    }
    Ok((side, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_urls_links_headers_and_uuids() {
        let line = "GET https://sub.example.invalid/api/secret123?token=abc x-hwid: 112233445566 vless://00000000-0000-0000-0000-000000000001@1.2.3.4:443#Test uuid=12345678-1234-1234-1234-1234567890ab";
        let clean = sanitize_log_line(line);
        assert!(!clean.contains("secret123"));
        assert!(!clean.contains("112233445566"));
        assert!(!clean.contains("vless://"));
        assert!(!clean.contains("12345678-1234"));
        assert!(clean.contains("[REDACTED]"));
        assert!(clean.contains("[REDACTED_PROXY_LINK]"));
        assert!(clean.contains("[REDACTED_UUID]"));
    }

    #[test]
    fn semver_and_sha256sums_parse_correctly() {
        assert_eq!(compare_semver("0.1.0", "v0.2.0"), Ordering::Less);
        assert_eq!(compare_semver("0.2.0", "v0.2.0"), Ordering::Equal);
        assert_eq!(compare_semver("1.0.0", "0.9.9"), Ordering::Greater);
        let sums = "1b63bede15a2b36cf19dba08fc05599dd217cfa34e2adb24246ce08d6a85a686  champy_pc-0.2.0-windows-x64-setup.exe\n";
        assert_eq!(
            parse_sha256sums(sums, "champy_pc-0.2.0-windows-x64-setup.exe").as_deref(),
            Some("1b63bede15a2b36cf19dba08fc05599dd217cfa34e2adb24246ce08d6a85a686")
        );
        assert!(parse_sha256sums(sums, "other.exe").is_none());
    }

    #[test]
    fn classifies_import_uris() {
        assert!(matches!(classify_import_uri("vless://id@host:443#DE"), Some(ImportKind::RawProfileLinks(_))));
        assert!(matches!(classify_import_uri("https://example.com/sub"), Some(ImportKind::SubscriptionUrl(_))));
        assert!(matches!(classify_import_uri("champy-theme:v1:abc"), Some(ImportKind::ThemePreset(_))));
        assert!(matches!(
            classify_import_uri("champy://import?url=https%3A%2F%2Fexample.com%2Fsub"),
            Some(ImportKind::SubscriptionUrl(u)) if u == "https://example.com/sub"
        ));
        assert!(classify_import_uri("just some plain text").is_none());
    }

    #[test]
    fn backup_roundtrip_and_wrong_password() {
        let mut p = BackupPayloadV1::default();
        p.settings.connection.kill_switch_enabled = true;
        p.settings.connection.enable_fakedns = true;
        let enc = encrypt_backup(&p, "strong-pass-123").expect("encrypt");
        assert!(enc.starts_with(BACKUP_MAGIC));
        let dec = decrypt_backup(&enc, "strong-pass-123").expect("decrypt");
        assert!(dec.settings.connection.kill_switch_enabled);
        assert!(dec.settings.connection.enable_fakedns);
        assert!(decrypt_backup(&enc, "wrong-password").is_err());
        assert!(encrypt_backup(&p, "123").is_err());
    }

    #[test]
    fn qr_matrix_renders_rgba() {
        let (side, rgba) = render_qr_rgba("vless://test@example.com:443#DE", 4).expect("qr");
        assert!(side > 80);
        assert_eq!(rgba.len(), side * side * 4);
    }
}
