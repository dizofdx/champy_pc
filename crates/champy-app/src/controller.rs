use crate::backend_ext::{
    check_app_update, download_and_prepare_update, geodata_sizes, run_node_speedtest,
    update_geodata_files, AppUpdateInfo,
};
use champy_core::auto_switch::{
    resolve_effective, should_switch, target_profile_id, AutoSwitchDebouncer, EffectiveNetwork,
};
use champy_core::ipc::{ServiceRequest, ServiceResponse, DEFAULT_SERVICE_NAME, DEFAULT_SERVICE_PIPE};
use champy_core::link_utils::{now_millis, redact_config_json, redact_url};
use champy_core::model::{
    AppSettings, DailyTrafficBucket, ExitIpInfo, GeoDatabasePreset, LossSample, Profile,
    RecoveryState, Subscription, TrafficSample, TunnelMode, TunnelState, TunnelTelemetry,
    UiLanguage, BULK_PING_CONCURRENCY, CONNECT_PING_DELAY_MS, PING_FAILED, PING_MEASURING,
    REGULAR_PING_CONCURRENCY, SPEED_POLL_INTERVAL_MS, STANDALONE_SUBSCRIPTION_ID,
};
use champy_core::security::{decrypt_backup, encrypt_backup, BackupPayloadV1};
use champy_core::parsers::subscription::{
    decode_body, is_nested_subscription_url, parse as parse_subscription_body,
};
use champy_core::ping::{measure_delay_via_http_proxy, run_bounded_probes};
use champy_core::spoof::{
    normalize_subscription_url, should_keep_spoof_headers_on_redirect, SpoofSettings,
    MAX_SUBSCRIPTION_BODY_BYTES, MAX_SUBSCRIPTION_REDIRECTS, NATIVE_USER_AGENT,
};
use champy_core::stats_client::{SpeedTracker, XrayStatsClient};
use champy_core::storage::{resolve_balancer_members, AppPaths, Repository};
use champy_core::sub_headers;
use champy_core::xray_config::{build_full, build_outbound, build_probe_config, DIRECT_TAG, PROXY_TAG};
use champy_win::accent::{is_windows_dark_mode, read_windows_accent_rgb};
use champy_win::autostart::set_autostart;
use champy_win::device_identity::read_device_identity;
use champy_win::dpapi::{protect_string, unprotect_string};
use champy_win::elevation::{
    launch_elevated_hidden, launch_elevated_hidden_with_handle, query_service_state,
    ServiceInstallState,
};
use champy_win::hash::verify_runtime_assets;
use champy_win::network::list_adapters;
use champy_win::notifications::show_balloon_notification;
use champy_win::pipe::{current_user_sid, send_request, send_request_with_retry};
use champy_win::process::XrayProcess;
use champy_win::proxy::{capture_wininet_snapshot, enable_system_proxy, restore_wininet_snapshot};
use champy_win::recovery::is_ipv6_disabled_in_registry;
use chrono::Datelike;
use std::collections::{HashMap, VecDeque};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

#[allow(dead_code)]
pub enum BackendCmd {
    ToggleConnect,
    Connect,
    Disconnect,
    SelectProfile(String),
    SelectFastestServer,
    SaveSettings(AppSettings),
    RegenerateSpoofIdentity,
    ResetSpoofToDevice,
    ImportSubscription { name: String, url: String },
    RefreshSubscription(String),
    DeleteSubscription(String),
    ImportRawProfiles(String),
    DeleteProfile(String),
    TogglePinProfile(String, bool),
    PingActive,
    PingSingle(String),
    PingAllVisible(Vec<String>),
    SetUiVisibility { main_visible: bool },
    FetchExitIp,
    SetKillSwitch(bool),
    UpdateGeodata(GeoDatabasePreset),
    StartSpeedtest(String),
    CancelSpeedtest,
    SystemResume,
    CheckAppUpdate,
    DownloadAppUpdate(AppUpdateInfo),
    ExportBackup { path: PathBuf, password: String },
    ImportBackup { path: PathBuf, password: String },
    InstallService,
    UninstallService,
    Shutdown,
}

#[derive(Clone)]
pub struct SharedState {
    pub settings: AppSettings,
    pub tunnel_state: TunnelState,
    pub active_mode: Option<TunnelMode>,
    pub active_profile_id: Option<String>,
    pub connected_at_ms: Option<i64>,
    pub telemetry: TunnelTelemetry,
    pub subscriptions: Vec<Subscription>,
    pub profiles: Vec<Profile>,
    pub logs: Vec<String>,
    pub last_config_redacted: String,
    pub error_banner: Option<String>,
    pub status_toast: Option<String>,
    pub is_pinging: bool,
    pub refreshing_sub_id: Option<String>,
    pub pinging_ids: Vec<String>,
    pub windows_dark: bool,
    pub windows_accent: Option<[u8; 3]>,
    pub ipv6_disabled_in_registry: bool,
    pub service_state: ServiceInstallState,
    pub xray_present: bool,
    pub wintun_present: bool,
    pub effective_network: Option<EffectiveNetwork>,
    pub filtered_virtual_count: usize,
    pub pending_auto_switch: Option<EffectiveNetwork>,
    pub assets_dir: PathBuf,
    pub daily_traffic: Vec<DailyTrafficBucket>,
    pub traffic_history: Vec<TrafficSample>,
    pub loss_history: Vec<LossSample>,
    pub xray_version: String,
    pub exit_ip: Option<ExitIpInfo>,
    pub exit_ip_loading: bool,
    pub exit_ip_error: Option<String>,
    pub active_tunnel_settings_dirty: bool,
    pub kill_switch_active: bool,
    pub session_rx_bytes: u64,
    pub session_tx_bytes: u64,
    pub geo_updating: bool,
    pub geo_sizes: (u64, u64),
    pub speedtest_profile_id: Option<String>,
    pub speedtest_results_mbps: HashMap<String, f64>,
    pub speedtest_error: Option<String>,
    pub update_checking: bool,
    pub available_update: Option<AppUpdateInfo>,
    pub update_downloading: bool,
    pub update_status: Option<String>,
    #[allow(dead_code)]
    pub data_dir: PathBuf,
}

pub struct BackendHandle {
    tx: mpsc::UnboundedSender<BackendCmd>,
    pub shared: Arc<Mutex<SharedState>>,
}

/// Resolves the user data directory:
/// - Portable mode: if a `portable` marker file exists next to `champy.exe`, stores all state in `<exe_dir>\data`.
/// - Installed mode: stores state in `%LOCALAPPDATA%\dizofdx\champy_pc\data`.
pub fn resolve_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if exe_dir.join("portable").exists() {
                let portable_data = exe_dir.join("data");
                let _ = std::fs::create_dir_all(&portable_data);
                return portable_data;
            }
        }
    }
    let dirs = directories::ProjectDirs::from("com", "dizofdx", "champy_pc")
        .expect("resolve app data directory");
    let data_dir = dirs.data_local_dir().to_path_buf();
    let _ = std::fs::create_dir_all(&data_dir);
    data_dir
}

impl BackendHandle {
    pub fn send(&self, cmd: BackendCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn spawn(ctx: egui::Context) -> Self {
        let data_dir = resolve_data_dir();
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        let asset_dir = if exe_dir.join("xray.exe").exists() {
            exe_dir.clone()
        } else {
            // Dev fallback: ./runtime/ next to repo root
            let runtime = PathBuf::from("runtime");
            if runtime.join("xray.exe").exists() {
                runtime
            } else {
                exe_dir.clone()
            }
        };

        let paths = AppPaths::from_data_dir(data_dir.clone(), asset_dir.clone());
        let mut settings = paths.load_settings();
        if let Some(sub_id) = Some(settings.connection.selected_subscription_id.clone()) {
            if sub_id.is_empty() {
                settings.connection.selected_subscription_id = STANDALONE_SUBSCRIPTION_ID.to_string();
            }
        }
        let dev = read_device_identity();
        let spoof_changed = settings.connection.spoof.ensure_identity_from_device(
            settings.ui.language,
            &dev.os_name,
            &dev.os_version,
            &dev.device_model,
            &dev.language,
            &dev.user_id,
            &dev.hwid,
        );
        settings.connection.spoof_mode = settings.connection.spoof.mode;
        if spoof_changed {
            let _ = paths.save_settings(&settings);
        }
        let telemetry = paths.load_telemetry();
        let daily_traffic = paths.load_daily_traffic();
        let xray_version = read_xray_version(&asset_dir);
        let shared = Arc::new(Mutex::new(SharedState {
            settings,
            tunnel_state: TunnelState::Down,
            active_mode: None,
            active_profile_id: None,
            connected_at_ms: None,
            telemetry,
            subscriptions: Vec::new(),
            profiles: Vec::new(),
            logs: Vec::new(),
            last_config_redacted: String::new(),
            error_banner: None,
            status_toast: None,
            is_pinging: false,
            refreshing_sub_id: None,
            pinging_ids: Vec::new(),
            windows_dark: is_windows_dark_mode(),
            windows_accent: read_windows_accent_rgb(),
            ipv6_disabled_in_registry: is_ipv6_disabled_in_registry(),
            service_state: query_service_state(DEFAULT_SERVICE_NAME),
            xray_present: asset_dir.join("xray.exe").exists(),
            wintun_present: asset_dir.join("wintun.dll").exists(),
            effective_network: None,
            filtered_virtual_count: 0,
            pending_auto_switch: None,
            assets_dir: asset_dir.clone(),
            daily_traffic,
            traffic_history: Vec::new(),
            loss_history: Vec::new(),
            xray_version,
            exit_ip: None,
            exit_ip_loading: false,
            exit_ip_error: None,
            active_tunnel_settings_dirty: false,
            kill_switch_active: false,
            session_rx_bytes: 0,
            session_tx_bytes: 0,
            geo_updating: false,
            geo_sizes: geodata_sizes(&asset_dir),
            speedtest_profile_id: None,
            speedtest_results_mbps: HashMap::new(),
            speedtest_error: None,
            update_checking: false,
            available_update: None,
            update_downloading: false,
            update_status: None,
            data_dir: data_dir.clone(),
        }));

        let (tx, rx) = mpsc::unbounded_channel();
        let shared_clone = shared.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(worker_loop(paths, shared_clone, ctx, rx));
        });

        Self { tx, shared }
    }
}

struct ActiveSession {
    mode: TunnelMode,
    profile_id: String,
    http_port: u16,
    socks_port: u16,
    api_port: u16,
    local_xray: Option<XrayProcess>,
    pipe_name: Option<String>,
    is_c3_helper: bool,
}

async fn worker_loop(
    paths: AppPaths,
    shared: Arc<Mutex<SharedState>>,
    ctx: egui::Context,
    mut rx: mpsc::UnboundedReceiver<BackendCmd>,
) {
    let logs_ring = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(400)));
    let push_log = |msg: String| {
        if let Ok(mut q) = logs_ring.lock() {
            if q.len() >= 400 {
                q.pop_front();
            }
            q.push_back(msg);
        }
    };

    // Crash recovery for WinINet System Proxy on startup
    let mut rec: RecoveryState = paths.load_recovery();
    if rec.dirty_proxy {
        if let Some(snap) = rec.wininet_backup.take() {
            let _ = restore_wininet_snapshot(&snap);
            push_log("[recovery] Restored dirty WinINet System Proxy snapshot".to_string());
        }
        rec.dirty_proxy = false;
        let _ = paths.save_recovery(&rec);
    }

    let repo = match Repository::open(&paths.db_path) {
        Ok(r) => r,
        Err(e) => {
            if let Ok(mut s) = shared.lock() {
                s.error_banner = Some(format!("SQLite error: {e}"));
            }
            ctx.request_repaint();
            return;
        }
    };

    reload_db_into_shared(&repo, &shared);
    ctx.request_repaint();

    let stats_client = XrayStatsClient::new().ok();
    let mut speed_tracker = SpeedTracker::default();
    let mut active: Option<ActiveSession> = None;
    let mut main_visible = true;

    let mut debouncer = AutoSwitchDebouncer::default();
    let mut stats_tick = tokio::time::interval(Duration::from_millis(SPEED_POLL_INTERVAL_MS));
    let mut loss_tick = tokio::time::interval(Duration::from_secs(15));
    let mut net_tick = tokio::time::interval(Duration::from_millis(1_000));
    let mut ui_tick = tokio::time::interval(Duration::from_millis(500));
    let mut last_daily_flush_ms: i64 = now_millis();
    let mut daily_dirty = false;
    let mut traffic_buf: VecDeque<TrafficSample> = VecDeque::with_capacity(420);
    let mut loss_buf: VecDeque<LossSample> = VecDeque::with_capacity(90);
    let speedtest_cancel = Arc::new(AtomicBool::new(false));
    let mut was_connected_before_sleep = false;
    let mut pending_resume_at: Option<tokio::time::Instant> = None;

    // One-time startup automation: auto-connect, 7-day geo check, 24h update check, expiry alerts.
    {
        let (auto_conn, geo_auto, geo_last, geo_preset, upd_auto, upd_last, notif_on, subs_snap) = {
            let s = shared.lock().unwrap();
            (
                s.settings.connection.auto_connect_on_start,
                s.settings.connection.geo_auto_update,
                s.settings.connection.geo_last_updated_ms,
                s.settings.connection.geo_preset,
                s.settings.connection.check_updates_on_start,
                s.settings.connection.last_update_check_ms,
                s.settings.connection.desktop_notifications,
                s.subscriptions.clone(),
            )
        };
        let now = now_millis();
        if auto_conn {
            start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
            debouncer.start(now);
        }
        if geo_auto && now.saturating_sub(geo_last) >= 7 * 86_400_000 {
            let ad = paths.asset_dir.clone();
            let sh = shared.clone();
            let p_save = paths.clone();
            let cx = ctx.clone();
            tokio::spawn(async move {
                if let Ok(mut s) = sh.lock() {
                    s.geo_updating = true;
                }
                if let Ok(sz) = update_geodata_files(&ad, geo_preset).await {
                    if let Ok(mut s) = sh.lock() {
                        s.geo_sizes = sz;
                        s.settings.connection.geo_last_updated_ms = now_millis();
                        let _ = p_save.save_settings(&s.settings);
                    }
                }
                if let Ok(mut s) = sh.lock() {
                    s.geo_updating = false;
                }
                cx.request_repaint();
            });
        }
        if upd_auto && now.saturating_sub(upd_last) >= 86_400_000 {
            let sh = shared.clone();
            let p_save = paths.clone();
            let cx = ctx.clone();
            tokio::spawn(async move {
                if let Ok(res) = check_app_update().await {
                    if let Ok(mut s) = sh.lock() {
                        s.settings.connection.last_update_check_ms = now_millis();
                        let _ = p_save.save_settings(&s.settings);
                        s.available_update = res;
                    }
                    cx.request_repaint();
                }
            });
        }
        if notif_on {
            maybe_notify_expiries(&paths, &shared, &subs_snap);
        }
    }

    loop {
        tokio::select! {
            cmd = rx.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    BackendCmd::Shutdown => {
                        if daily_dirty {
                            if let Ok(s) = shared.lock() {
                                let _ = paths.save_daily_traffic(&s.daily_traffic);
                            }
                        }
                        stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                        break;
                    }
                    BackendCmd::SetUiVisibility { main_visible: mv } => {
                        main_visible = mv;
                    }
                    BackendCmd::SaveSettings(mut new_settings) => {
                        let (autostart_changed, routing_dirty) = {
                            let old = shared.lock().map(|s| s.settings.connection.clone()).ok();
                            let a = old.as_ref().is_some_and(|c| c.autostart_windows != new_settings.connection.autostart_windows);
                                let r = active.is_some()
                                    && old.as_ref().is_some_and(|c| {
                                        c.routing_mode != new_settings.connection.routing_mode
                                            || c.bypass_lan != new_settings.connection.bypass_lan
                                            || c.block_udp_443 != new_settings.connection.block_udp_443
                                            || c.tun_ipv6 != new_settings.connection.tun_ipv6
                                            || c.enable_fakedns != new_settings.connection.enable_fakedns
                                            || c.tun_dns != new_settings.connection.tun_dns
                                    });
                            (a, r)
                        };
                        if autostart_changed {
                            if let Ok(exe) = std::env::current_exe() {
                                let _ = set_autostart(new_settings.connection.autostart_windows, &exe);
                            }
                        }
                        let dev = read_device_identity();
                        new_settings.connection.spoof.ensure_identity_from_device(
                            new_settings.ui.language,
                            &dev.os_name,
                            &dev.os_version,
                            &dev.device_model,
                            &dev.language,
                            &dev.user_id,
                            &dev.hwid,
                        );
                        new_settings.connection.spoof_mode = new_settings.connection.spoof.mode;
                        let _ = paths.save_settings(&new_settings);
                        if let Ok(mut s) = shared.lock() {
                            s.settings = new_settings;
                            if routing_dirty {
                                s.active_tunnel_settings_dirty = true;
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::RegenerateSpoofIdentity => {
                        let mode_summary = if let Ok(mut s) = shared.lock() {
                            s.settings.connection.spoof.regenerate_identity();
                            s.settings.connection.spoof_mode = s.settings.connection.spoof.mode;
                            let _ = paths.save_settings(&s.settings);
                            let ru = s.settings.ui.language == UiLanguage::Ru;
                            s.status_toast = Some(
                                if ru {
                                    "Личность маскировки обновлена"
                                } else {
                                    "Spoof identity regenerated"
                                }
                                .to_string(),
                            );
                            s.settings.connection.spoof.log_summary()
                        } else {
                            String::new()
                        };
                        if !mode_summary.is_empty() {
                            push_log(format!("[sub] Identity regenerated ({mode_summary})"));
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::ResetSpoofToDevice => {
                        let dev = read_device_identity();
                        let log_msg = if let Ok(mut s) = shared.lock() {
                            s.settings.connection.spoof.apply_device_identity(
                                &dev.os_name,
                                &dev.os_version,
                                &dev.device_model,
                                &dev.language,
                                &dev.user_id,
                                &dev.hwid,
                            );
                            s.settings.connection.spoof_mode = s.settings.connection.spoof.mode;
                            let _ = paths.save_settings(&s.settings);
                            let ru = s.settings.ui.language == UiLanguage::Ru;
                            s.status_toast = Some(
                                if ru {
                                    "Данные маскировки сброшены на параметры этого ПК"
                                } else {
                                    "Spoof fingerprint reset to this PC"
                                }
                                .to_string(),
                            );
                            format!(
                                "[sub] Spoof reset to PC: os={} ver={} model={} lang={} ({})",
                                dev.os_name,
                                dev.os_version,
                                dev.device_model,
                                dev.language,
                                s.settings.connection.spoof.log_summary()
                            )
                        } else {
                            String::new()
                        };
                        if !log_msg.is_empty() {
                            push_log(log_msg);
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::ToggleConnect => {
                        if active.is_some() {
                            stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                            debouncer.stop();
                        } else {
                            start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                            debouncer.start(now_millis());
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::Connect => {
                        start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                        debouncer.start(now_millis());
                        ctx.request_repaint();
                    }
                    BackendCmd::Disconnect => {
                        stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                        debouncer.stop();
                        ctx.request_repaint();
                    }
                    BackendCmd::SelectProfile(id) => {
                        let should_reconnect = active.is_some();
                        if let Ok(mut s) = shared.lock() {
                            let sub_id = s.profiles.iter().find(|p| p.id == id)
                                .map(|p| p.subscription_id.clone().unwrap_or_else(|| STANDALONE_SUBSCRIPTION_ID.to_string()));
                            s.settings.connection.selected_profile_id = Some(id.clone());
                            if let Some(sid) = sub_id {
                                s.settings.connection.selected_subscription_id = sid;
                            }
                            record_recent_profile(&mut s.settings.connection.last_used_profile_ids, &id);
                            let _ = paths.save_settings(&s.settings);
                        }
                        let _ = repo.set_profile_last_used(&id, now_millis());
                        reload_db_into_shared(&repo, &shared);
                        if should_reconnect {
                            stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                            start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::SelectFastestServer => {
                        let best = repo
                            .list_all_profiles()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|p| p.is_selectable() && p.profile_type != champy_core::ProfileType::Balancer)
                            .filter_map(|p| p.test_delay_ms.filter(|&d| d > 0).map(|d| (d, p.id, p.remarks)))
                            .min_by_key(|(d, _, _)| *d);
                        if let Some((ms, id, remarks)) = best {
                            let should_reconnect = active.is_some();
                            if let Ok(mut s) = shared.lock() {
                                s.settings.connection.selected_profile_id = Some(id.clone());
                                record_recent_profile(&mut s.settings.connection.last_used_profile_ids, &id);
                                s.status_toast = Some(format!("Выбран быстрейший: {remarks} ({ms} мс)"));
                                let _ = paths.save_settings(&s.settings);
                            }
                            if should_reconnect {
                                stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                                start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                            }
                        } else if let Ok(mut s) = shared.lock() {
                            s.status_toast = Some("Сначала выполните пинг серверов".to_string());
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::ImportSubscription { name, url } => {
                        let spoof = shared
                            .lock()
                            .map(|s| s.settings.connection.spoof.clone())
                            .unwrap_or_default();
                        push_log(format!("[sub] Fetching {} ({})", redact_url(&url), spoof.log_summary()));
                        match fetch_subscription(&url, &spoof, 0, &push_log).await {
                            Ok((meta, parsed)) => {
                                let sub_id = uuid::Uuid::new_v4().to_string();
                                let sub_name = if !name.trim().is_empty() {
                                    name.trim().to_string()
                                } else {
                                    meta.title.unwrap_or_else(|| "Подписка".to_string())
                                };
                                let sub = Subscription {
                                    id: sub_id.clone(),
                                    name: sub_name,
                                    url: protect_string(url.trim()),
                                    upload_bytes: meta.upload_bytes,
                                    download_bytes: meta.download_bytes,
                                    total_bytes: meta.total_bytes,
                                    expire_epoch_seconds: meta.expire_epoch_seconds,
                                    update_interval_hours: meta.update_interval_hours,
                                    auto_update: true,
                                    last_updated_at: now_millis(),
                                    geodata_sources: meta.geodata_sources,
                                    routing_profile_url: meta.routing_profile_url,
                                    support_url: meta.support_url,
                                    web_page_url: meta.web_page_url,
                                    announcement: meta.announcement,
                                    logo_url: meta.logo_url,
                                };
                                let _ = repo.upsert_subscription(&sub);
                                let _ = repo.replace_subscription_profiles(&sub_id, parsed);
                                if let Ok(mut s) = shared.lock() {
                                    s.settings.connection.selected_subscription_id = sub_id;
                                    s.status_toast = Some("Подписка добавлена".to_string());
                                    s.error_banner = None;
                                    let _ = paths.save_settings(&s.settings);
                                }
                                reload_db_into_shared(&repo, &shared);
                            }
                            Err(e) => {
                                if let Ok(mut s) = shared.lock() {
                                    s.error_banner = Some(e);
                                }
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::RefreshSubscription(sub_id) => {
                        let spoof = shared
                            .lock()
                            .map(|s| s.settings.connection.spoof.clone())
                            .unwrap_or_default();
                        let sub_opt = repo.list_subscriptions().ok().and_then(|v| v.into_iter().find(|s| s.id == sub_id));
                        if let Some(mut sub) = sub_opt {
                            let plain_url = unprotect_string(&sub.url);
                            if let Ok(mut s) = shared.lock() {
                                s.refreshing_sub_id = Some(sub_id.clone());
                            }
                            ctx.request_repaint();
                            push_log(format!("[sub] Refreshing {} ({})", redact_url(&plain_url), spoof.log_summary()));
                            match fetch_subscription(&plain_url, &spoof, 0, &push_log).await {
                                Ok((meta, parsed)) => {
                                    if let Some(t) = meta.title {
                                        if sub.name.is_empty() { sub.name = t; }
                                    }
                                    sub.upload_bytes = meta.upload_bytes;
                                    sub.download_bytes = meta.download_bytes;
                                    sub.total_bytes = meta.total_bytes;
                                    sub.expire_epoch_seconds = meta.expire_epoch_seconds;
                                    sub.update_interval_hours = meta.update_interval_hours;
                                    sub.last_updated_at = now_millis();
                                    sub.geodata_sources = meta.geodata_sources;
                                    sub.announcement = meta.announcement;
                                    let _ = repo.upsert_subscription(&sub);
                                    let _ = repo.replace_subscription_profiles(&sub_id, parsed);
                                    if let Ok(mut s) = shared.lock() {
                                        s.status_toast = Some("Подписка обновлена".to_string());
                                        s.error_banner = None;
                                    }
                                    reload_db_into_shared(&repo, &shared);
                                }
                                Err(e) => {
                                    if let Ok(mut s) = shared.lock() {
                                        s.error_banner = Some(e);
                                    }
                                }
                            }
                            if let Ok(mut s) = shared.lock() {
                                s.refreshing_sub_id = None;
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::DeleteSubscription(sub_id) => {
                        let _ = repo.delete_subscription(&sub_id);
                        if let Ok(mut s) = shared.lock() {
                            if s.settings.connection.selected_subscription_id == sub_id {
                                s.settings.connection.selected_subscription_id = STANDALONE_SUBSCRIPTION_ID.to_string();
                                let _ = paths.save_settings(&s.settings);
                            }
                        }
                        reload_db_into_shared(&repo, &shared);
                        ctx.request_repaint();
                    }
                    BackendCmd::ImportRawProfiles(raw) => {
                        let parsed = parse_subscription_body(&raw);
                        if parsed.is_empty() {
                            if let Ok(mut s) = shared.lock() {
                                s.error_banner = Some("Не найдено ни одной поддерживаемой ссылки/конфига".to_string());
                            }
                        } else {
                            let count = parsed.len();
                            let _ = repo.insert_standalone_profiles(parsed);
                            if let Ok(mut s) = shared.lock() {
                                s.settings.connection.selected_subscription_id = STANDALONE_SUBSCRIPTION_ID.to_string();
                                s.status_toast = Some(format!("Импортировано профилей: {count}"));
                                s.error_banner = None;
                                let _ = paths.save_settings(&s.settings);
                            }
                            reload_db_into_shared(&repo, &shared);
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::DeleteProfile(id) => {
                        let _ = repo.delete_profile(&id);
                        reload_db_into_shared(&repo, &shared);
                        ctx.request_repaint();
                    }
                    BackendCmd::TogglePinProfile(id, pinned) => {
                        let _ = repo.set_profile_pinned(&id, pinned);
                        reload_db_into_shared(&repo, &shared);
                        ctx.request_repaint();
                    }
                    BackendCmd::PingActive => {
                        if let Some(sess) = &active {
                            let http_port = sess.http_port;
                            let test_url = shared.lock().map(|s| s.settings.connection.delay_test_url.clone()).unwrap_or_default();
                            patch_telemetry_ping(&paths, &shared, Some(PING_MEASURING));
                            ctx.request_repaint();
                            let ms = measure_delay_via_http_proxy(http_port, &test_url, Duration::from_secs(5)).await;
                            patch_telemetry_ping(&paths, &shared, Some(ms.unwrap_or(PING_FAILED)));
                            ctx.request_repaint();
                        }
                    }
                    BackendCmd::PingSingle(id) => {
                        if let Ok(Some(p)) = repo.profile_by_id(&id) {
                            let test_url = shared.lock().map(|s| s.settings.connection.delay_test_url.clone()).unwrap_or_default();
                            if let Ok(mut s) = shared.lock() {
                                s.pinging_ids.push(id.clone());
                            }
                            ctx.request_repaint();
                            let ms = probe_profiles_batch(&paths, active.as_ref(), vec![p], &test_url, 1).await;
                            if let Some((_, val)) = ms.into_iter().next() {
                                let _ = repo.set_profile_delay(&id, val, now_millis());
                            }
                            if let Ok(mut s) = shared.lock() {
                                s.pinging_ids.retain(|x| x != &id);
                            }
                            reload_db_into_shared(&repo, &shared);
                            ctx.request_repaint();
                        }
                    }
                    BackendCmd::PingAllVisible(ids) => {
                        let targets: Vec<Profile> = ids.iter()
                            .filter_map(|id| repo.profile_by_id(id).ok().flatten())
                            .filter(|p| p.is_selectable() && p.profile_type != champy_core::ProfileType::Balancer)
                            .collect();
                        if !targets.is_empty() {
                            let test_url = shared.lock().map(|s| s.settings.connection.delay_test_url.clone()).unwrap_or_default();
                            if let Ok(mut s) = shared.lock() {
                                s.is_pinging = true;
                                s.pinging_ids = targets.iter().map(|p| p.id.clone()).collect();
                            }
                            ctx.request_repaint();
                            let concurrency = if targets.len() > 45 { BULK_PING_CONCURRENCY } else { REGULAR_PING_CONCURRENCY };
                            let results = probe_profiles_batch(&paths, active.as_ref(), targets, &test_url, concurrency).await;
                            let ts = now_millis();
                            for (pid, delay) in results {
                                let _ = repo.set_profile_delay(&pid, delay, ts);
                            }
                            if let Ok(mut s) = shared.lock() {
                                s.is_pinging = false;
                                s.pinging_ids.clear();
                            }
                            reload_db_into_shared(&repo, &shared);
                            ctx.request_repaint();
                        }
                    }
                    BackendCmd::FetchExitIp => {
                        let Some(sess) = &active else {
                            if let Ok(mut s) = shared.lock() {
                                s.exit_ip = None;
                                s.exit_ip_loading = false;
                                s.exit_ip_error = Some("Туннель не подключён".to_string());
                            }
                            ctx.request_repaint();
                            continue;
                        };
                        let socks_port = sess.socks_port;
                        let shared_ip = shared.clone();
                        let ctx_ip = ctx.clone();
                        if let Ok(mut s) = shared.lock() {
                            s.exit_ip_loading = true;
                            s.exit_ip_error = None;
                        }
                        ctx.request_repaint();
                        tokio::spawn(async move {
                            let res = fetch_exit_ip_via_socks(socks_port).await;
                            if let Ok(mut s) = shared_ip.lock() {
                                s.exit_ip_loading = false;
                                if s.tunnel_state == TunnelState::Up {
                                    match res {
                                        Ok(info) => {
                                            s.exit_ip = Some(info);
                                            s.exit_ip_error = None;
                                        }
                                        Err(e) => {
                                            s.exit_ip_error = Some(e);
                                        }
                                    }
                                }
                            }
                            ctx_ip.request_repaint();
                        });
                    }
                    BackendCmd::SetKillSwitch(enabled) => {
                        let (bypass_lan, endpoints) = if let Ok(mut s) = shared.lock() {
                            s.settings.connection.kill_switch_enabled = enabled;
                            let _ = paths.save_settings(&s.settings);
                            let ep = active_server_endpoints(&s.settings.connection.selected_profile_id, &s.profiles);
                            (s.settings.connection.bypass_lan, ep)
                        } else {
                            (true, Vec::new())
                        };
                        if let Some(sess) = &active {
                            if let Some(pipe) = &sess.pipe_name {
                                match send_request(
                                    pipe,
                                    &ServiceRequest::SetKillSwitch {
                                        enabled,
                                        bypass_lan,
                                        server_endpoints: endpoints,
                                    },
                                ) {
                                    Ok(ServiceResponse::Ok { .. }) => {
                                        if let Ok(mut s) = shared.lock() {
                                            s.kill_switch_active = enabled;
                                            s.status_toast = Some(if enabled {
                                                "Kill Switch активирован (WFP)".to_string()
                                            } else {
                                                "Kill Switch отключён".to_string()
                                            });
                                        }
                                    }
                                    Ok(ServiceResponse::Error { message }) | Err(message) => {
                                        if let Ok(mut s) = shared.lock() {
                                            s.error_banner = Some(format!("Kill Switch: {message}"));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        } else if !enabled {
                            if let Ok(mut s) = shared.lock() {
                                s.kill_switch_active = false;
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::UpdateGeodata(preset) => {
                        if let Ok(mut s) = shared.lock() {
                            s.settings.connection.geo_preset = preset;
                            s.geo_updating = true;
                            let _ = paths.save_settings(&s.settings);
                        }
                        ctx.request_repaint();
                        let ad = paths.asset_dir.clone();
                        let sh = shared.clone();
                        let p_save = paths.clone();
                        let cx = ctx.clone();
                        tokio::spawn(async move {
                            let res = update_geodata_files(&ad, preset).await;
                            if let Ok(mut s) = sh.lock() {
                                s.geo_updating = false;
                                match res {
                                    Ok(sz) => {
                                        s.geo_sizes = sz;
                                        s.settings.connection.geo_last_updated_ms = now_millis();
                                        let _ = p_save.save_settings(&s.settings);
                                        s.status_toast = Some("Гео-базы geoip/geosite успешно обновлены".to_string());
                                    }
                                    Err(e) => {
                                        s.error_banner = Some(format!("Ошибка обновления гео-баз: {e}"));
                                    }
                                }
                            }
                            cx.request_repaint();
                        });
                    }
                    BackendCmd::StartSpeedtest(profile_id) => {
                        if let Ok(Some(prof)) = repo.profile_by_id(&profile_id) {
                            speedtest_cancel.store(false, Ordering::Relaxed);
                            let cancel = speedtest_cancel.clone();
                            let active_port = active
                                .as_ref()
                                .filter(|a| a.profile_id == profile_id)
                                .map(|a| a.http_port);
                            let ad = paths.asset_dir.clone();
                            let dd = paths.data_dir.clone();
                            let sh = shared.clone();
                            let cx = ctx.clone();
                            if let Ok(mut s) = shared.lock() {
                                s.speedtest_profile_id = Some(profile_id.clone());
                                s.speedtest_error = None;
                            }
                            cx.request_repaint();
                            tokio::spawn(async move {
                                let res = run_node_speedtest(&ad, &dd, &prof, active_port, cancel).await;
                                if let Ok(mut s) = sh.lock() {
                                    if s.speedtest_profile_id.as_deref() == Some(profile_id.as_str()) {
                                        s.speedtest_profile_id = None;
                                    }
                                    match res {
                                        Ok(mbps) => {
                                            s.speedtest_results_mbps.insert(profile_id, mbps);
                                            s.status_toast = Some(format!("Скорость узла: {mbps:.1} Mbps"));
                                        }
                                        Err(e) => {
                                            if e.contains("отменён") {
                                                s.speedtest_error = None;
                                                s.status_toast = Some(e);
                                            } else {
                                                s.speedtest_error = Some(e.clone());
                                                s.error_banner = Some(e);
                                            }
                                        }
                                    }
                                }
                                cx.request_repaint();
                            });
                        }
                    }
                    BackendCmd::CancelSpeedtest => {
                        speedtest_cancel.store(true, Ordering::Relaxed);
                        if let Ok(mut s) = shared.lock() {
                            s.speedtest_profile_id = None;
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::SystemResume => {
                        let (should_reconnect, notif) = shared
                            .lock()
                            .map(|s| {
                                (
                                    s.settings.connection.auto_reconnect_on_resume,
                                    s.settings.connection.desktop_notifications,
                                )
                            })
                            .unwrap_or((false, false));
                        if should_reconnect && (active.is_some() || was_connected_before_sleep) {
                            was_connected_before_sleep = true;
                            pending_resume_at = Some(tokio::time::Instant::now() + Duration::from_millis(2500));
                            push_log("[power] System resumed; scheduling VPN reconnect in 2.5s".to_string());
                            if notif {
                                show_balloon_notification("champy_pc", "Восстановление соединения после сна…");
                            }
                        }
                    }
                    BackendCmd::CheckAppUpdate => {
                        if let Ok(mut s) = shared.lock() {
                            s.update_checking = true;
                            s.update_status = None;
                        }
                        ctx.request_repaint();
                        let sh = shared.clone();
                        let p_save = paths.clone();
                        let cx = ctx.clone();
                        tokio::spawn(async move {
                            let res = check_app_update().await;
                            if let Ok(mut s) = sh.lock() {
                                s.update_checking = false;
                                s.settings.connection.last_update_check_ms = now_millis();
                                let _ = p_save.save_settings(&s.settings);
                                match res {
                                    Ok(Some(info)) => {
                                        s.update_status = Some(format!("Доступна новая версия {}", info.tag_name));
                                        s.available_update = Some(info);
                                    }
                                    Ok(None) => {
                                        s.available_update = None;
                                        s.update_status = Some(format!("Установлена последняя версия (v{})", env!("CARGO_PKG_VERSION")));
                                    }
                                    Err(e) => {
                                        s.update_status = Some(e);
                                    }
                                }
                            }
                            cx.request_repaint();
                        });
                    }
                    BackendCmd::DownloadAppUpdate(info) => {
                        if let Ok(mut s) = shared.lock() {
                            s.update_downloading = true;
                            s.update_status = Some("Загрузка и проверка SHA-256…".to_string());
                        }
                        ctx.request_repaint();
                        let sh = shared.clone();
                        let cx = ctx.clone();
                        tokio::spawn(async move {
                            let res = download_and_prepare_update(&info).await;
                            if let Ok(mut s) = sh.lock() {
                                s.update_downloading = false;
                                match res {
                                    Ok(msg) => {
                                        s.status_toast = Some(msg.clone());
                                        s.update_status = Some(msg);
                                    }
                                    Err(e) => {
                                        s.error_banner = Some(e.clone());
                                        s.update_status = Some(e);
                                    }
                                }
                            }
                            cx.request_repaint();
                        });
                    }
                    BackendCmd::ExportBackup { path, password } => {
                        let settings = shared.lock().map(|s| s.settings.clone()).unwrap_or_default();
                        let subs = repo.list_subscriptions().unwrap_or_default();
                        let standalone = repo
                            .list_all_profiles()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|p| {
                                p.subscription_id.is_none()
                                    || p.subscription_id.as_deref() == Some(STANDALONE_SUBSCRIPTION_ID)
                            })
                            .collect();
                        let payload = BackupPayloadV1 {
                            schema_version: 1,
                            exported_at_ms: now_millis(),
                            settings,
                            subscriptions: subs,
                            standalone_profiles: standalone,
                        };
                        match encrypt_backup(&payload, &password).and_then(|blob| {
                            std::fs::write(&path, blob).map_err(|e| format!("write backup: {e}"))
                        }) {
                            Ok(()) => {
                                if let Ok(mut s) = shared.lock() {
                                    s.status_toast = Some("Зашифрованный бэкап сохранён".to_string());
                                }
                            }
                            Err(e) => {
                                if let Ok(mut s) = shared.lock() {
                                    s.error_banner = Some(e);
                                }
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::ImportBackup { path, password } => {
                        let res = std::fs::metadata(&path)
                            .map_err(|e| format!("read meta: {e}"))
                            .and_then(|m| {
                                if m.len() > champy_core::security::MAX_BACKUP_FILE_BYTES as u64 + 128 {
                                    Err("Файл бэкапа слишком велик".to_string())
                                } else {
                                    std::fs::read(&path).map_err(|e| format!("read backup: {e}"))
                                }
                            })
                            .and_then(|bytes| decrypt_backup(&bytes, &password));
                        match res {
                            Ok(payload) => {
                                let _ = paths.save_settings(&payload.settings);
                                for sub in payload.subscriptions {
                                    let _ = repo.upsert_subscription(&sub);
                                }
                                if !payload.standalone_profiles.is_empty() {
                                    let _ = repo.insert_standalone_profiles(payload.standalone_profiles);
                                }
                                if let Ok(mut s) = shared.lock() {
                                    s.settings = payload.settings;
                                    s.status_toast = Some("Бэкап расшифрован и импортирован".to_string());
                                }
                                reload_db_into_shared(&repo, &shared);
                            }
                            Err(e) => {
                                if let Ok(mut s) = shared.lock() {
                                    s.error_banner = Some(e);
                                }
                            }
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::InstallService => {
                        let svc_exe = paths.asset_dir.join("champy-service.exe");
                        let sid = current_user_sid().unwrap_or_default();
                        let args = if sid.is_empty() { "--install".to_string() } else { format!("--install --user-sid {sid}") };
                        let res = launch_elevated_hidden(&svc_exe, &args);
                        if let Ok(mut s) = shared.lock() {
                            match res {
                                Ok(()) => s.status_toast = Some("Запрошена установка ChampyVpnService…".to_string()),
                                Err(e) => s.error_banner = Some(e),
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        if let Ok(mut s) = shared.lock() {
                            s.service_state = query_service_state(DEFAULT_SERVICE_NAME);
                        }
                        ctx.request_repaint();
                    }
                    BackendCmd::UninstallService => {
                        let svc_exe = paths.asset_dir.join("champy-service.exe");
                        let res = launch_elevated_hidden(&svc_exe, "--uninstall");
                        if let Ok(mut s) = shared.lock() {
                            match res {
                                Ok(()) => s.status_toast = Some("Запрошено удаление службы…".to_string()),
                                Err(e) => s.error_banner = Some(e),
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        if let Ok(mut s) = shared.lock() {
                            s.service_state = query_service_state(DEFAULT_SERVICE_NAME);
                        }
                        ctx.request_repaint();
                    }
                }
            }
            _ = stats_tick.tick() => {
                // Poll Xray StatsService only while the main window is visible.
                if main_visible {
                    if let Some(sess) = &active {
                        if let Some(client) = &stats_client {
                            if let Ok(counters) = client.query_outbound_traffic(sess.api_port, PROXY_TAG).await {
                                let now = now_millis();
                                let (down_bps, up_bps, d_down, d_up) = speed_tracker.update_with_delta(counters, now);
                                let cutoff = now - 15 * 60_000;
                                traffic_buf.push_back(TrafficSample { ts_ms: now, down_bps, up_bps });
                                while traffic_buf.front().is_some_and(|s| s.ts_ms < cutoff) {
                                    traffic_buf.pop_front();
                                }
                                let today = local_epoch_day();
                                if let Ok(mut s) = shared.lock() {
                                    s.telemetry.patch_speed(down_bps, up_bps, now);
                                    let _ = paths.save_telemetry(&s.telemetry);
                                    s.traffic_history = traffic_buf.iter().copied().collect();
                                    if d_down > 0 || d_up > 0 {
                                        s.session_rx_bytes = s.session_rx_bytes.saturating_add(d_down);
                                        s.session_tx_bytes = s.session_tx_bytes.saturating_add(d_up);
                                        add_daily_bucket(&mut s.daily_traffic, today, d_down, d_up);
                                        daily_dirty = true;
                                    }
                                    if daily_dirty && now - last_daily_flush_ms >= 30_000 {
                                        let _ = paths.save_daily_traffic(&s.daily_traffic);
                                        last_daily_flush_ms = now;
                                        daily_dirty = false;
                                    }
                                }
                                ctx.request_repaint();
                            }
                        }
                    }
                }
            }
            _ = loss_tick.tick() => {
                if main_visible {
                    if let Some(sess) = &active {
                        let http_port = sess.http_port;
                        let test_url = shared.lock().map(|s| s.settings.connection.delay_test_url.clone()).unwrap_or_default();
                        let ms = measure_delay_via_http_proxy(http_port, &test_url, Duration::from_secs(4)).await;
                        let now = now_millis();
                        let cutoff = now - 15 * 60_000;
                        loss_buf.push_back(LossSample { ts_ms: now, lost: ms.is_none() });
                        while loss_buf.front().is_some_and(|s| s.ts_ms < cutoff) {
                            loss_buf.pop_front();
                        }
                        if let Ok(mut s) = shared.lock() {
                            s.loss_history = loss_buf.iter().copied().collect();
                            if ms.is_some() {
                                s.telemetry.patch_ping(ms, now);
                            }
                        }
                        ctx.request_repaint();
                    }
                }
            }
            _ = net_tick.tick() => {
                let adapters = list_adapters();
                let filtered = adapters.iter().filter(|a| a.is_virtual_or_vpn).count();
                let (prefer_eth, auto_enabled, conn_settings, current_prof) = {
                    let s = shared.lock().unwrap();
                    (
                        s.settings.connection.preferred_transport_is_ethernet,
                        s.settings.connection.network_auto_switch_enabled,
                        s.settings.connection.clone(),
                        active.as_ref().map(|a| a.profile_id.clone()),
                    )
                };
                let eff = resolve_effective(&adapters, prefer_eth);
                if let Ok(mut s) = shared.lock() {
                    s.effective_network = eff.clone();
                    s.filtered_virtual_count = filtered;
                }
                if auto_enabled && active.is_some() {
                    let now = now_millis();
                    debouncer.on_sample(eff, now);
                    if let Ok(mut s) = shared.lock() {
                        s.pending_auto_switch = debouncer.pending().cloned();
                    }
                    if let Some(ready) = debouncer.poll_ready(now) {
                        let target = target_profile_id(&conn_settings, &ready);
                        if should_switch(true, true, current_prof.as_deref(), target.as_deref()) {
                            let tid = target.unwrap();
                            let valid = repo.profile_by_id(&tid).ok().flatten().is_some_and(|p| p.is_selectable());
                            if valid {
                                push_log(format!("[auto-switch] {:?} -> switching to profile {tid}", ready.transport));
                                let notif = if let Ok(mut s) = shared.lock() {
                                    s.settings.connection.selected_profile_id = Some(tid.clone());
                                    let _ = paths.save_settings(&s.settings);
                                    s.settings.connection.desktop_notifications
                                } else {
                                    false
                                };
                                if notif {
                                    show_balloon_notification("champy_pc", "Автопереключение профиля по изменению сети");
                                }
                                stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                                start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                            } else {
                                // Safely clear deleted/unsupported slot (matches champy #expiemember)
                                push_log(format!("[auto-switch] Target {tid} missing/unsupported; clearing slot"));
                                if let Ok(mut s) = shared.lock() {
                                    if s.settings.connection.wifi_profile_id.as_deref() == Some(tid.as_str()) {
                                        s.settings.connection.wifi_profile_id = None;
                                    }
                                    if s.settings.connection.ethernet_profile_id.as_deref() == Some(tid.as_str()) {
                                        s.settings.connection.ethernet_profile_id = None;
                                    }
                                    s.settings.connection.ssid_profile_rules.retain(|_, v| v != &tid);
                                    let _ = paths.save_settings(&s.settings);
                                }
                            }
                        }
                        ctx.request_repaint();
                    }
                }
            }
            _ = ui_tick.tick() => {
                // Execute debounced post-resume VPN reconnect when due.
                if let Some(due) = pending_resume_at {
                    if tokio::time::Instant::now() >= due {
                        pending_resume_at = None;
                        was_connected_before_sleep = false;
                        stop_active(&paths, &mut active, &mut speed_tracker, &shared, &push_log);
                        start_active(&paths, &repo, &mut active, &mut speed_tracker, &shared, logs_ring.clone(), &push_log).await;
                        ctx.request_repaint();
                    }
                }
                // Pull fresh logs, Kill Switch status & service state lazily
                let mut combined_logs: Vec<String> = logs_ring.lock().map(|q| q.iter().cloned().collect()).unwrap_or_default();
                let mut svc_ks_active: Option<bool> = None;
                let mut svc_dropped = false;
                if let Some(sess) = &active {
                    if let Some(pipe) = &sess.pipe_name {
                        if let Ok(ServiceResponse::Status { running, kill_switch_active, .. }) = send_request(pipe, &ServiceRequest::GetStatus) {
                            svc_ks_active = Some(kill_switch_active);
                            if !running {
                                svc_dropped = true;
                            }
                        }
                        if let Ok(ServiceResponse::Logs { lines }) = send_request(pipe, &ServiceRequest::GetLogs) {
                            combined_logs.extend(lines);
                        }
                    }
                }
                let notif_drop = if svc_dropped {
                    let mut s = shared.lock().unwrap();
                    s.tunnel_state = TunnelState::Down;
                    s.connected_at_ms = None;
                    s.kill_switch_active = svc_ks_active.unwrap_or(false);
                    s.settings.connection.desktop_notifications
                } else {
                    false
                };
                if svc_dropped && notif_drop {
                    show_balloon_notification("champy_pc", "Соединение VPN прервалось");
                }
                if let Ok(mut s) = shared.lock() {
                    s.logs = combined_logs;
                    if let Some(ks) = svc_ks_active {
                        s.kill_switch_active = ks;
                    }
                    s.windows_dark = is_windows_dark_mode();
                    s.windows_accent = read_windows_accent_rgb();
                    s.service_state = query_service_state(DEFAULT_SERVICE_NAME);
                }
            }
        }
    }
}

async fn start_active(
    paths: &AppPaths,
    repo: &Repository,
    active: &mut Option<ActiveSession>,
    speed_tracker: &mut SpeedTracker,
    shared: &Arc<Mutex<SharedState>>,
    logs_ring: Arc<Mutex<VecDeque<String>>>,
    push_log: &impl Fn(String),
) {
    let conn = {
        let mut s = shared.lock().unwrap();
        s.tunnel_state = TunnelState::Connecting;
        s.error_banner = None;
        s.settings.connection.clone()
    };

    let Some(profile_id) = conn.selected_profile_id.clone() else {
        set_down_error(shared, "Сначала выберите сервер".to_string());
        return;
    };
    let Ok(Some(profile)) = repo.profile_by_id(&profile_id) else {
        set_down_error(shared, "Выбранный профиль не найден".to_string());
        return;
    };
    let all_rows = repo.list_all_profiles().unwrap_or_default();
    let members = if profile.profile_type == champy_core::ProfileType::Balancer {
        resolve_balancer_members(&profile, &all_rows)
    } else {
        Vec::new()
    };

    let http_port = pick_free_port(conn.http_port);
    let socks_port = pick_free_port(conn.socks_port);
    let api_port = pick_free_port(10085);
    let ipv6_off = is_ipv6_disabled_in_registry();

    let built = match build_full(&profile, &members, &conn, http_port, socks_port, api_port, ipv6_off) {
        Ok(b) => b,
        Err(e) => {
            set_down_error(shared, format!("Ошибка генерации конфига: {e}"));
            return;
        }
    };

    if let Ok(mut s) = shared.lock() {
        s.last_config_redacted = redact_config_json(&built.json);
    }

    if conn.tunnel_mode == TunnelMode::SystemProxy {
        let xray_exe = paths.asset_dir.join("xray.exe");
        if !xray_exe.exists() {
            set_down_error(
                shared,
                format!("xray.exe не найден в {}. Запустите scripts/fetch-assets.ps1.", paths.asset_dir.display()),
            );
            return;
        }
        if let Err(e) = verify_runtime_assets(&paths.asset_dir) {
            set_down_error(shared, format!("Проверка SHA-256 не пройдена: {e}"));
            return;
        }
        let cfg_path = paths.data_dir.join("config.runtime.json");
        if let Err(e) = std::fs::write(&cfg_path, &built.json) {
            set_down_error(shared, format!("Не удалось записать config.runtime.json: {e}"));
            return;
        }
        match XrayProcess::spawn(&xray_exe, &cfg_path, &paths.asset_dir, api_port, logs_ring) {
            Ok(proc) => {
                if let Ok(snap) = capture_wininet_snapshot() {
                    let rec = RecoveryState {
                        dirty_proxy: true,
                        wininet_backup: Some(snap),
                        active_pid: Some(proc.pid()),
                        updated_at_ms: now_millis(),
                        ..RecoveryState::default()
                    };
                    let _ = paths.save_recovery(&rec);
                }
                if let Err(e) = enable_system_proxy(http_port, conn.bypass_lan) {
                    push_log(format!("[proxy/warn] WinINet enable failed: {e}"));
                }
                speed_tracker.reset();
                *active = Some(ActiveSession {
                    mode: TunnelMode::SystemProxy,
                    profile_id: profile.id,
                    http_port,
                    socks_port,
                    api_port,
                    local_xray: Some(proc),
                    pipe_name: None,
                    is_c3_helper: false,
                });
                push_log(format!("[core] System Proxy UP (http=127.0.0.1:{http_port}, socks=127.0.0.1:{socks_port})"));
            }
            Err(e) => {
                set_down_error(shared, e);
                return;
            }
        }
    } else {
        // Native TUN: prefer installed C2 ChampyVpnService (no UAC prompt); fallback to C3 on-demand elevated helper.
        let svc_running = query_service_state(DEFAULT_SERVICE_NAME) == ServiceInstallState::Running;
        let (pipe_name, is_c3) = if svc_running && conn.prefer_service_for_tun {
            (DEFAULT_SERVICE_PIPE.to_string(), false)
        } else {
            let helper_exe = paths.asset_dir.join("champy-service.exe");
            if !helper_exe.exists() {
                set_down_error(shared, "champy-service.exe не найден для запуска Native TUN".to_string());
                return;
            }
            let pipe = format!(r"\\.\pipe\champy_pc_helper_{}", uuid::Uuid::new_v4().simple());
            let sid = current_user_sid().unwrap_or_default();
            let pid = std::process::id();
            let args = if sid.trim().is_empty() {
                format!("--helper --pipe {pipe} --client-pid {pid}")
            } else {
                format!("--helper --pipe {pipe} --user-sid {} --client-pid {pid}", sid.trim())
            };
            push_log(format!("[tun] Launching elevated helper for {pipe}"));
            let helper_proc = match launch_elevated_hidden_with_handle(&helper_exe, &args) {
                Ok(h) => h,
                Err(e) => {
                    push_log(format!("[tun/err] {e}"));
                    set_down_error(shared, e);
                    return;
                }
            };
            // Wait up to 20s (150ms steps) for the elevated helper pipe to become ready.
            let mut ready = false;
            let mut last_err = String::new();
            for _ in 0..133 {
                if helper_proc.has_exited() {
                    set_down_error(
                        shared,
                        "Helper завершился до создания Named Pipe (см. C:\\ProgramData\\champy_pc\\helper.log)".to_string(),
                    );
                    return;
                }
                match send_request_with_retry(&pipe, &ServiceRequest::Ping, Duration::ZERO) {
                    Ok(ServiceResponse::Ok { .. }) => {
                        ready = true;
                        break;
                    }
                    Ok(ServiceResponse::Error { message }) => {
                        last_err = message;
                    }
                    Err(e) => {
                        last_err = e;
                    }
                    _ => {}
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            if !ready {
                push_log(format!("[tun/err] Helper pipe timeout: {last_err}"));
                set_down_error(
                    shared,
                    format!(
                        "Helper не ответил по Named Pipe за 20 с ({last_err}). См. C:\\ProgramData\\champy_pc\\helper.log"
                    ),
                );
                return;
            }
            (pipe, true)
        };

        let server_endpoints: Vec<String> = if profile.profile_type == champy_core::ProfileType::Balancer {
            members.iter().map(|m| m.server.clone()).collect()
        } else {
            vec![profile.server.clone()]
        };
        let resp = send_request(
            &pipe_name,
            &ServiceRequest::StartTun {
                config_json: built.json,
                api_port,
                kill_switch_enabled: conn.kill_switch_enabled,
                bypass_lan: conn.bypass_lan,
                server_endpoints,
            },
        );
        match resp {
            Ok(ServiceResponse::Ok { message }) => {
                speed_tracker.reset();
                *active = Some(ActiveSession {
                    mode: TunnelMode::Tun,
                    profile_id: profile.id,
                    http_port,
                    socks_port,
                    api_port,
                    local_xray: None,
                    pipe_name: Some(pipe_name),
                    is_c3_helper: is_c3,
                });
                push_log(format!("[tun] {message}"));
            }
            Ok(ServiceResponse::Error { message }) => {
                if is_c3 {
                    let _ = send_request(&pipe_name, &ServiceRequest::Shutdown);
                }
                push_log(format!("[tun/err] {message}"));
                set_down_error(shared, message);
                return;
            }
            Err(e) => {
                if is_c3 {
                    let _ = send_request(&pipe_name, &ServiceRequest::Shutdown);
                }
                push_log(format!("[tun/err] IPC error: {e}"));
                set_down_error(shared, format!("IPC error: {e}"));
                return;
            }
            _ => {}
        }
    }

    if let Ok(mut s) = shared.lock() {
        s.tunnel_state = TunnelState::Up;
        s.active_mode = active.as_ref().map(|a| a.mode);
        s.active_profile_id = active.as_ref().map(|a| a.profile_id.clone());
        s.connected_at_ms = Some(now_millis());
        s.session_rx_bytes = 0;
        s.session_tx_bytes = 0;
        s.kill_switch_active = conn.tunnel_mode == TunnelMode::Tun && conn.kill_switch_enabled;
        s.active_tunnel_settings_dirty = false;
        s.exit_ip = None;
        s.exit_ip_error = None;
        s.telemetry.patch_ping(Some(PING_MEASURING), now_millis());
    }

    // Delayed initial live ping matching champy CONNECT_PING_DELAY_MS = 1_200ms
    let live_port = http_port;
    let test_url = conn.delay_test_url.clone();
    let shared_p = shared.clone();
    let recovery_tel_path = paths.telemetry_path.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(CONNECT_PING_DELAY_MS)).await;
        let ms = measure_delay_via_http_proxy(live_port, &test_url, Duration::from_secs(5)).await;
        if let Ok(mut s) = shared_p.lock() {
            if s.tunnel_state == TunnelState::Up {
                s.telemetry.patch_ping(Some(ms.unwrap_or(PING_FAILED)), now_millis());
                let _ = champy_core::storage::write_atomic_json(&recovery_tel_path, &s.telemetry);
            }
        }
    });
}

fn stop_active(
    paths: &AppPaths,
    active: &mut Option<ActiveSession>,
    speed_tracker: &mut SpeedTracker,
    shared: &Arc<Mutex<SharedState>>,
    push_log: &impl Fn(String),
) {
    let Some(mut sess) = active.take() else {
        return;
    };
    if let Ok(mut s) = shared.lock() {
        s.tunnel_state = TunnelState::Disconnecting;
    }
    if sess.mode == TunnelMode::SystemProxy {
        let mut rec = paths.load_recovery();
        if let Some(snap) = rec.wininet_backup.take() {
            let _ = restore_wininet_snapshot(&snap);
        }
        rec.dirty_proxy = false;
        rec.active_pid = None;
        let _ = paths.save_recovery(&rec);
        if let Some(mut proc) = sess.local_xray.take() {
            proc.stop_graceful(Duration::from_millis(2_500));
        }
        let _ = std::fs::remove_file(paths.data_dir.join("config.runtime.json"));
        push_log("[core] System Proxy stopped cleanly".to_string());
    } else if let Some(pipe) = &sess.pipe_name {
        let req = if sess.is_c3_helper {
            ServiceRequest::Shutdown
        } else {
            ServiceRequest::StopTun
        };
        let _ = send_request(pipe, &req);
        push_log("[tun] Native TUN stopped cleanly".to_string());
    }

    speed_tracker.reset();
    if let Ok(mut s) = shared.lock() {
        let _ = paths.save_daily_traffic(&s.daily_traffic);
        s.tunnel_state = TunnelState::Down;
        s.active_mode = None;
        s.active_profile_id = None;
        s.connected_at_ms = None;
        s.session_rx_bytes = 0;
        s.session_tx_bytes = 0;
        s.kill_switch_active = false;
        s.active_tunnel_settings_dirty = false;
        s.exit_ip = None;
        s.exit_ip_loading = false;
        s.exit_ip_error = None;
        s.telemetry.reset(now_millis());
        let _ = paths.save_telemetry(&s.telemetry);
    }
}

fn record_recent_profile(list: &mut Vec<String>, id: &str) {
    list.retain(|x| x != id);
    list.insert(0, id.to_string());
    list.truncate(5);
}

fn active_server_endpoints(selected_id: &Option<String>, profiles: &[Profile]) -> Vec<String> {
    let Some(id) = selected_id.as_deref() else {
        return Vec::new();
    };
    let Some(p) = profiles.iter().find(|pr| pr.id == id) else {
        return Vec::new();
    };
    if p.profile_type == champy_core::ProfileType::Balancer {
        resolve_balancer_members(p, profiles)
            .into_iter()
            .map(|m| m.server)
            .collect()
    } else {
        vec![p.server.clone()]
    }
}

fn maybe_notify_expiries(paths: &AppPaths, shared: &Arc<Mutex<SharedState>>, subs: &[Subscription]) {
    let now_s = champy_core::link_utils::now_epoch_seconds();
    let now_ms = now_millis();
    let mut alerts = Vec::new();
    if let Ok(mut s) = shared.lock() {
        let mut changed = false;
        for sub in subs {
            if sub.expire_epoch_seconds <= now_s {
                continue;
            }
            let days_left = (sub.expire_epoch_seconds - now_s) / 86_400;
            let bucket = if days_left <= 1 {
                Some("1d")
            } else if days_left <= 3 {
                Some("3d")
            } else {
                None
            };
            if let Some(b) = bucket {
                let key = format!("{}:{b}", sub.id);
                let last = s.settings.connection.notified_expiry_keys.get(&key).copied().unwrap_or(0);
                if now_ms.saturating_sub(last) >= 86_400_000 {
                    s.settings.connection.notified_expiry_keys.insert(key, now_ms);
                    changed = true;
                    alerts.push(format!("Подписка «{}» истекает через ~{} дн.", sub.name, days_left.max(1)));
                }
            }
        }
        if changed {
            let _ = paths.save_settings(&s.settings);
        }
    }
    for msg in alerts {
        show_balloon_notification("champy_pc", &msg);
    }
}

fn local_epoch_day() -> i64 {
    chrono::Local::now().date_naive().num_days_from_ce() as i64 - 719_163
}

fn add_daily_bucket(week: &mut Vec<DailyTrafficBucket>, today: i64, rx: u64, tx: u64) {
    let first_day = today - 6;
    week.retain(|b| b.epoch_day >= first_day && b.epoch_day <= today);
    if let Some(entry) = week.iter_mut().find(|b| b.epoch_day == today) {
        entry.rx_bytes = entry.rx_bytes.saturating_add(rx);
        entry.tx_bytes = entry.tx_bytes.saturating_add(tx);
    } else {
        week.push(DailyTrafficBucket {
            epoch_day: today,
            rx_bytes: rx,
            tx_bytes: tx,
        });
    }
    week.sort_by_key(|b| b.epoch_day);
}

fn read_xray_version(asset_dir: &Path) -> String {
    let p = asset_dir.join("asset-hashes.json");
    if let Ok(raw) = std::fs::read_to_string(p) {
        let clean = raw.trim_start_matches('\u{FEFF}').trim();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(clean) {
            for key in ["xray_version", "xrayVersion", "version"] {
                if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                    if !s.trim().is_empty() {
                        return s.trim().to_string();
                    }
                }
            }
        }
    }
    "v26.12.22".to_string()
}

fn set_down_error(shared: &Arc<Mutex<SharedState>>, msg: String) {
    if let Ok(mut s) = shared.lock() {
        s.tunnel_state = TunnelState::Down;
        s.active_mode = None;
        s.active_profile_id = None;
        s.connected_at_ms = None;
        s.error_banner = Some(msg);
    }
}

fn patch_telemetry_ping(paths: &AppPaths, shared: &Arc<Mutex<SharedState>>, ping: Option<i64>) {
    if let Ok(mut s) = shared.lock() {
        s.telemetry.patch_ping(ping, now_millis());
        let _ = paths.save_telemetry(&s.telemetry);
    }
}

async fn fetch_exit_ip_via_socks(socks_port: u16) -> Result<ExitIpInfo, String> {
    // Strictly route through active loopback SOCKS5h proxy (remote DNS, zero direct fallback!).
    let proxy = reqwest::Proxy::all(format!("socks5h://127.0.0.1:{socks_port}"))
        .map_err(|e| format!("SOCKS5 proxy error: {e}"))?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let resp = client
        .get("https://ipwho.is/")
        .send()
        .await
        .map_err(|e| format!("Не удалось определить Exit IP: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Exit IP HTTP {}", resp.status()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Не удалось прочитать ответ Exit IP: {e}"))?;
    if body.len() > 32 * 1024 {
        return Err("Ответ Exit IP превышает лимит размера".to_string());
    }
    let v: serde_json::Value = serde_json::from_str(&body)
        .map_err(|e| format!("Некорректный ответ Exit IP: {e}"))?;
    if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
        return Err("Сервис Exit IP вернул ошибку".to_string());
    }
    let ip = v
        .get("ip")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "IP отсутствует в ответе".to_string())?
        .to_string();
    Ok(ExitIpInfo {
        ip,
        country_code: v.get("country_code").and_then(|x| x.as_str()).map(str::to_string),
        country: v.get("country").and_then(|x| x.as_str()).map(str::to_string),
        city: v.get("city").and_then(|x| x.as_str()).map(str::to_string),
        fetched_at_ms: now_millis(),
    })
}

fn reload_db_into_shared(repo: &Repository, shared: &Arc<Mutex<SharedState>>) {
    let subs = repo.list_subscriptions().unwrap_or_default();
    let profs = repo.list_all_profiles().unwrap_or_default();
    if let Ok(mut s) = shared.lock() {
        s.subscriptions = subs;
        s.profiles = profs;
    }
}

fn pick_free_port(preferred: u16) -> u16 {
    if preferred > 0 && TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

async fn fetch_subscription(
    raw_url: &str,
    spoof: &SpoofSettings,
    depth: u8,
    push_log: &impl Fn(String),
) -> Result<(sub_headers::SubscriptionMetadata, Vec<Profile>), String> {
    if depth > 2 {
        return Err("Слишком глубокая вложенность подписок".to_string());
    }
    let normalized = normalize_subscription_url(raw_url);
    let origin_url = url::Url::parse(&normalized)
        .map_err(|e| format!("Некорректный URL подписки: {e}"))?;
    if !matches!(origin_url.scheme(), "http" | "https") {
        return Err("Подписка должна использовать схему http:// или https://".to_string());
    }

    // Disable auto-redirects and follow 301/302/303/307/308 manually so we keep ALL spoof
    // headers (`User-Agent`, `x-hwid`, `X-Device-ID`, `x-device-*`) on valid HTTPS redirects
    // (including mirror/CDN domains used by panels), while blocking https->http downgrade.
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let spoof_headers = spoof.build_headers(env!("CARGO_PKG_VERSION"));
    let diag = SpoofSettings::diagnostic_summary(&spoof_headers, spoof.mode, spoof.send_hwid);
    let mut current_url = origin_url.clone();
    let mut resp = None;
    let mut hops: usize = 0;
    let mut last_status: u16 = 0;

    for hop in 0..=MAX_SUBSCRIPTION_REDIRECTS {
        hops = hop;
        let mut req = client.get(current_url.clone());
        let keep_spoof = should_keep_spoof_headers_on_redirect(&origin_url, &current_url);
        if keep_spoof {
            for (name, value) in &spoof_headers {
                req = req.header(name.as_str(), value.as_str());
            }
        } else {
            req = req
                .header("User-Agent", NATIVE_USER_AGENT)
                .header("Accept", "*/*");
        }
        let r = req.send().await.map_err(|e| {
            push_log(format!("[sub/err] {diag} hops={hops} net_err={e}"));
            format!("Ошибка загрузки подписки: {e}")
        })?;
        let status = r.status();
        last_status = status.as_u16();
        if matches!(last_status, 301 | 302 | 303 | 307 | 308) {
            if hop >= MAX_SUBSCRIPTION_REDIRECTS {
                push_log(format!("[sub/err] {diag} status={last_status} hops={hops} too_many_redirects"));
                return Err("Слишком много перенаправлений при загрузке подписки".to_string());
            }
            let Some(loc) = r.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) else {
                push_log(format!("[sub/err] {diag} status={last_status} hops={hops} missing_location"));
                return Err(format!("Сервер вернул HTTP {status} без заголовка Location"));
            };
            let next = current_url
                .join(loc.trim())
                .map_err(|e| format!("Некорректный адрес перенаправления: {e}"))?;
            if !matches!(next.scheme(), "http" | "https") {
                return Err("Небезопасная схема перенаправления".to_string());
            }
            current_url = next;
            continue;
        }
        if !status.is_success() {
            push_log(format!("[sub/err] {diag} status={last_status} hops={hops}"));
            return Err(format!("Сервер подписки вернул HTTP {status}"));
        }
        resp = Some(r);
        break;
    }

    let mut resp = resp.ok_or_else(|| "Пустой ответ от сервера подписки".to_string())?;
    let mut header_map: HashMap<String, Vec<String>> = HashMap::new();
    for (k, v) in resp.headers() {
        if let Ok(vs) = v.to_str() {
            header_map
                .entry(k.as_str().to_ascii_lowercase())
                .or_default()
                .push(vs.to_string());
        }
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Ошибка чтения ответа: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_SUBSCRIPTION_BODY_BYTES {
            return Err("Ответ подписки превышает лимит 8 МБ".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    let body = String::from_utf8_lossy(&bytes).into_owned();
    if body.trim().is_empty() {
        push_log(format!("[sub/err] {diag} status={last_status} hops={hops} servers=0 empty_body"));
        return Err("Пустой ответ от сервера подписки".to_string());
    }
    let decoded = decode_body(&body);
    let meta = sub_headers::parse_response(&header_map, &decoded);
    if let Some(nested) = is_nested_subscription_url(&decoded) {
        push_log(format!("[sub] {diag} status={last_status} hops={hops} nested_redirect"));
        return Box::pin(fetch_subscription(&nested, spoof, depth + 1, push_log)).await;
    }
    let profiles = parse_subscription_body(&decoded);
    push_log(format!(
        "[sub/ok] {diag} status={last_status} hops={hops} servers={}",
        profiles.len()
    ));
    if profiles.is_empty() {
        return Err("Подписка не содержит поддерживаемых конфигов".to_string());
    }
    Ok((meta, profiles))
}

/// Runs bounded `#DIR` latency probes without spawning 6 separate `xray.exe` processes:
/// - When TUN is inactive: spawns **one** temporary probe `xray.exe` with 1:1 loopback HTTP ports.
/// - When TUN is active: hot-adds temporary probe inbounds/outbounds/rules inside main `xray.exe`
///   via `HandlerService` IPC so traffic shares `outboundGuard` and WFP exemption, then removes tags cleanly.
async fn probe_profiles_batch(
    paths: &AppPaths,
    active: Option<&ActiveSession>,
    targets: Vec<Profile>,
    test_url: &str,
    concurrency: usize,
) -> Vec<(String, Option<i64>)> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut port_entries: Vec<(String, u16, &Profile)> = Vec::new();
    let mut probe_items: Vec<(String, u16)> = Vec::new();
    for (idx, p) in targets.iter().enumerate() {
        let port = pick_free_port(0);
        let tag = format!("p{idx}");
        port_entries.push((tag, port, p));
        probe_items.push((p.id.clone(), port));
    }

    if let Some(sess) = active.filter(|a| a.mode == TunnelMode::Tun) {
        if let Some(pipe) = &sess.pipe_name {
            let mut added_tags = Vec::new();
            for (tag, port, profile) in &port_entries {
                let in_tag = format!("probe-in-{tag}");
                let out_tag = format!("probe-out-{tag}");
                if let Ok(ob) = build_outbound(profile, &out_tag) {
                    let ib = serde_json::json!({
                        "inbounds": [{
                            "tag": in_tag,
                            "listen": "127.0.0.1",
                            "port": port,
                            "protocol": "http",
                            "settings": { "allowTransparent": false }
                        }]
                    });
                    let ob_wrap = serde_json::json!({ "outbounds": [ob] });
                    let rule_wrap = serde_json::json!({
                        "routing": {
                            "rules": [{
                                "ruleTag": format!("rule-{out_tag}"),
                                "type": "field",
                                "inboundTag": [in_tag],
                                "outboundTag": out_tag
                            }]
                        }
                    });
                    if matches!(
                        send_request(
                            pipe,
                            &ServiceRequest::AddOutbound {
                                outbound_json: ob_wrap.to_string(),
                                inbound_json: ib.to_string(),
                                rule_json: rule_wrap.to_string(),
                            }
                        ),
                        Ok(ServiceResponse::Ok { .. })
                    ) {
                        added_tags.push((in_tag, out_tag));
                    }
                }
            }
            let mut results = Vec::new();
            run_bounded_probes(
                probe_items,
                test_url.to_string(),
                concurrency,
                Duration::from_secs(4),
                |id, ms| results.push((id, ms)),
            )
            .await;
            for (in_tag, out_tag) in added_tags {
                let _ = send_request(
                    pipe,
                    &ServiceRequest::RemoveProbeTag {
                        inbound_tag: in_tag,
                        outbound_tag: out_tag,
                    },
                );
            }
            let _ = DIRECT_TAG;
            return results;
        }
    }

    // Non-TUN path: one temporary probe xray.exe for the whole batch
    let xray_exe = paths.asset_dir.join("xray.exe");
    if !xray_exe.exists() {
        return targets.into_iter().map(|p| (p.id, None)).collect();
    }
    let Ok(cfg_json) = build_probe_config(&port_entries) else {
        return targets.into_iter().map(|p| (p.id, None)).collect();
    };
    let cfg_path = paths.data_dir.join(format!("probe-{}.json", uuid::Uuid::new_v4().simple()));
    if std::fs::write(&cfg_path, cfg_json).is_err() {
        return targets.into_iter().map(|p| (p.id, None)).collect();
    }
    let dummy_logs = Arc::new(Mutex::new(VecDeque::new()));
    let Ok(mut probe_proc) = XrayProcess::spawn(&xray_exe, &cfg_path, &paths.asset_dir, 0, dummy_logs) else {
        let _ = std::fs::remove_file(&cfg_path);
        return targets.into_iter().map(|p| (p.id, None)).collect();
    };
    tokio::time::sleep(Duration::from_millis(450)).await;
    let mut results = Vec::new();
    run_bounded_probes(
        probe_items,
        test_url.to_string(),
        concurrency,
        Duration::from_secs(4),
        |id, ms| results.push((id, ms)),
    )
    .await;
    probe_proc.stop_graceful(Duration::from_millis(1_000));
    let _ = std::fs::remove_file(&cfg_path);
    results
}
