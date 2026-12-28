use crate::spoof::SpoofSettings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const STANDALONE_SUBSCRIPTION_ID: &str = "__standalone__";
pub const DEFAULT_TEST_URL: &str = "https://www.gstatic.com/generate_204";
pub const BACKUP_TEST_URL: &str = "https://cp.cloudflare.com/generate_204";
pub const DEFAULT_TUN_NAME: &str = "champy0";
pub const DEFAULT_TUN_DESC: &str = "Champy Wintun";
pub const DEFAULT_TUN_MTU: u32 = 1500;
pub const REGULAR_PING_CONCURRENCY: usize = 6;
pub const BULK_PING_CONCURRENCY: usize = 6;
pub const WIDGET_SPEED_INTERVAL_MS: u64 = 2_500;
pub const CONNECT_PING_DELAY_MS: u64 = 1_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileType {
    Vmess,
    Vless,
    Trojan,
    Shadowsocks,
    Socks,
    Http,
    Wireguard,
    Hysteria2,
    Balancer,
    Naive,
}

impl ProfileType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vmess => "vmess",
            Self::Vless => "vless",
            Self::Trojan => "trojan",
            Self::Shadowsocks => "ss",
            Self::Socks => "socks",
            Self::Http => "http",
            Self::Wireguard => "wireguard",
            Self::Hysteria2 => "hy2",
            Self::Balancer => "balancer",
            Self::Naive => "naive",
        }
    }

    pub fn xray_protocol(self) -> Option<&'static str> {
        match self {
            Self::Vmess => Some("vmess"),
            Self::Vless => Some("vless"),
            Self::Trojan => Some("trojan"),
            Self::Shadowsocks => Some("shadowsocks"),
            Self::Socks => Some("socks"),
            Self::Http => Some("http"),
            Self::Wireguard => Some("wireguard"),
            Self::Hysteria2 => Some("hysteria"),
            Self::Balancer | Self::Naive => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub subscription_id: Option<String>,
    pub profile_type: ProfileType,
    pub remarks: String,
    pub server: String,
    pub server_port: u16,
    pub password: String,
    pub username: String,
    pub method: String,
    pub flow: String,
    pub network: String,
    pub header_type: String,
    pub host: String,
    pub path: String,
    pub service_name: String,
    pub authority: String,
    pub mode: String,
    pub seed: String,
    pub xhttp_extra: Option<String>,
    pub security: String,
    pub sni: String,
    pub fingerprint: String,
    pub alpn: String,
    pub allow_insecure: bool,
    pub tls_trust_cert: Option<String>,
    pub public_key: String,
    pub short_id: String,
    pub spider_x: String,
    pub obfs_password: String,
    pub port_hopping: String,
    pub port_hopping_interval: String,
    pub hysteria_up_mbps: Option<u32>,
    pub hysteria_down_mbps: Option<u32>,
    pub wg_secret_key: String,
    pub wg_preshared_key: String,
    pub wg_local_address: String,
    pub wg_mtu: u16,
    pub wg_reserved: String,
    pub balancer_strategy: String,
    pub balancer_member_keys: Vec<String>,
    pub routing_rules: String,
    pub geodata_sources: String,
    pub link_key: String,
    pub pinned: bool,
    pub concealed: bool,
    pub hidden: bool,
    pub test_delay_ms: Option<i64>,
    pub test_delay_at: i64,
    pub last_used_at: i64,
    pub sort_order: i64,
}

impl Default for ProfileType {
    fn default() -> Self {
        Self::Vless
    }
}

impl Profile {
    pub fn is_unsupported_by_xray(&self) -> bool {
        let net = self.network.to_ascii_lowercase();
        self.profile_type == ProfileType::Naive || net == "http" || net == "h2"
    }

    pub fn is_selectable(&self) -> bool {
        !self.hidden && !self.concealed && !self.is_unsupported_by_xray()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Subscription {
    pub id: String,
    pub name: String,
    /// Stored encrypted via DPAPI when available in desktop settings; NEVER logged.
    pub url: String,
    pub upload_bytes: i64,
    pub download_bytes: i64,
    pub total_bytes: i64,
    pub expire_epoch_seconds: i64,
    pub update_interval_hours: Option<u32>,
    pub auto_update: bool,
    pub last_updated_at: i64,
    pub geodata_sources: String,
    pub routing_profile_url: Option<String>,
    pub support_url: Option<String>,
    pub web_page_url: Option<String>,
    pub announcement: Option<String>,
    pub logo_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    Disabled,
    Global,
    BypassRu,
    BypassCn,
    BypassIr,
    BypassAf,
    BypassId,
    BypassTr,
    BypassBr,
}

impl Default for RoutingMode {
    fn default() -> Self {
        Self::BypassRu
    }
}

impl RoutingMode {
    pub const ALL: &'static [RoutingMode] = &[
        Self::Disabled,
        Self::Global,
        Self::BypassRu,
        Self::BypassCn,
        Self::BypassIr,
        Self::BypassAf,
        Self::BypassId,
        Self::BypassTr,
        Self::BypassBr,
    ];

    pub fn region(self) -> Option<&'static str> {
        match self {
            Self::Disabled | Self::Global => None,
            Self::BypassRu => Some("ru"),
            Self::BypassCn => Some("cn"),
            Self::BypassIr => Some("ir"),
            Self::BypassAf => Some("af"),
            Self::BypassId => Some("id"),
            Self::BypassTr => Some("tr"),
            Self::BypassBr => Some("br"),
        }
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Disabled => "Весь трафик (без правил)",
            Self::Global => "По подписке (Global)",
            Self::BypassRu => "Обход РФ (BYPASS_RU)",
            Self::BypassCn => "Обход Китая (BYPASS_CN)",
            Self::BypassIr => "Обход Ирана (BYPASS_IR)",
            Self::BypassAf => "Обход Афганистана (BYPASS_AF)",
            Self::BypassId => "Обход Индонезии (BYPASS_ID)",
            Self::BypassTr => "Обход Турции (BYPASS_TR)",
            Self::BypassBr => "Обход Бразилии (BYPASS_BR)",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Disabled => "All traffic (no rules)",
            Self::Global => "Follow subscription (Global)",
            Self::BypassRu => "Bypass Russia (RU)",
            Self::BypassCn => "Bypass China (CN)",
            Self::BypassIr => "Bypass Iran (IR)",
            Self::BypassAf => "Bypass Afghanistan (AF)",
            Self::BypassId => "Bypass Indonesia (ID)",
            Self::BypassTr => "Bypass Turkey (TR)",
            Self::BypassBr => "Bypass Brazil (BR)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomRouteStage {
    Blocked,
    Direct,
    Proxy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomRouting {
    pub enabled: bool,
    pub stage_order: Vec<CustomRouteStage>,
    pub blocked: Vec<String>,
    pub direct: Vec<String>,
    pub proxy: Vec<String>,
}

impl Default for CustomRouting {
    fn default() -> Self {
        Self {
            enabled: false,
            stage_order: vec![
                CustomRouteStage::Blocked,
                CustomRouteStage::Direct,
                CustomRouteStage::Proxy,
            ],
            blocked: Vec::new(),
            direct: Vec::new(),
            proxy: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelMode {
    SystemProxy,
    Tun,
}

impl Default for TunnelMode {
    fn default() -> Self {
        Self::SystemProxy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelState {
    Down,
    Connecting,
    Up,
    Disconnecting,
}

impl Default for TunnelState {
    fn default() -> Self {
        Self::Down
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServersSort {
    Order,
    Name,
    Ping,
    LastUsed,
}

impl Default for ServersSort {
    fn default() -> Self {
        Self::Order
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpoofMode {
    Happ,
    Incy,
    Off,
}

impl Default for SpoofMode {
    fn default() -> Self {
        Self::Happ
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
    Amoled,
}

impl Default for ThemeMode {
    fn default() -> Self {
        Self::Dark
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    Olive,
    Adaptive,
    Red,
    Orange,
    Yellow,
    Green,
    Sky,
    Blue,
    Indigo,
    Violet,
    Mono,
    Rainbow,
    Custom,
}

impl Default for Accent {
    fn default() -> Self {
        Self::Olive
    }
}

impl Accent {
    pub const PRESETS: &'static [Accent] = &[
        Self::Olive,
        Self::Adaptive,
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Sky,
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Mono,
        Self::Rainbow,
        Self::Custom,
    ];

    /// OKLCH hue angles matching Chumpy's `chumpy-theme.css` (`112` = warm olive-sage).
    pub fn oklch_hue(self) -> f32 {
        match self {
            Self::Olive => 112.0,
            Self::Red => 25.0,
            Self::Orange => 55.0,
            Self::Yellow => 92.0,
            Self::Green => 145.0,
            Self::Sky | Self::Adaptive => 230.0,
            Self::Blue => 255.0,
            Self::Indigo => 282.0,
            Self::Violet => 310.0,
            Self::Mono | Self::Rainbow | Self::Custom => 112.0,
        }
    }

    pub fn hue(self) -> f32 {
        match self {
            Self::Olive => 78.0,
            Self::Red => 4.0,
            Self::Orange => 30.0,
            Self::Yellow => 52.0,
            Self::Green => 145.0,
            Self::Sky | Self::Adaptive => 211.0,
            Self::Blue => 217.0,
            Self::Indigo => 248.0,
            Self::Violet => 285.0,
            Self::Mono | Self::Rainbow | Self::Custom => 78.0,
        }
    }

    pub fn label(self, ru: bool) -> &'static str {
        match self {
            Self::Olive => if ru { "Оливка" } else { "Olive" },
            Self::Adaptive => if ru { "Windows" } else { "Windows" },
            Self::Red => if ru { "Алый" } else { "Red" },
            Self::Orange => if ru { "Янтарь" } else { "Orange" },
            Self::Yellow => if ru { "Золото" } else { "Yellow" },
            Self::Green => if ru { "Шалфей" } else { "Green" },
            Self::Sky => if ru { "Небо" } else { "Sky" },
            Self::Blue => if ru { "Синий" } else { "Blue" },
            Self::Indigo => if ru { "Индиго" } else { "Indigo" },
            Self::Violet => if ru { "Фиолет" } else { "Violet" },
            Self::Mono => if ru { "Моно" } else { "Mono" },
            Self::Rainbow => if ru { "Радуга" } else { "Rainbow" },
            Self::Custom => if ru { "Свой" } else { "Custom" },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    Ru,
    En,
}

impl Default for UiLanguage {
    fn default() -> Self {
        Self::Ru
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessSplitMode {
    Off,
    BypassListed,
    ProxyOnlyListed,
}

impl Default for ProcessSplitMode {
    fn default() -> Self {
        Self::BypassListed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WfpLeakPreset {
    Off,
    DnsAndMisconfig,
    AllExceptLan,
}

impl Default for WfpLeakPreset {
    fn default() -> Self {
        Self::DnsAndMisconfig
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionSettings {
    pub selected_subscription_id: String,
    pub selected_profile_id: Option<String>,
    pub tunnel_mode: TunnelMode,
    pub routing_mode: RoutingMode,
    pub bypass_lan: bool,
    pub tun_ipv6: bool,
    pub tun_mtu: u32,
    pub tun_dns: Vec<String>,
    pub wfp_leak_preset: WfpLeakPreset,
    pub process_split_mode: ProcessSplitMode,
    pub process_list: Vec<String>,
    pub block_udp_443: bool,
    pub custom_routing: CustomRouting,
    pub unmerge_configs: bool,
    pub hide_duplicate_profiles: bool,
    pub servers_sort: ServersSort,
    pub auto_ping_on_start: bool,
    pub delay_test_url: String,
    pub spoof_mode: SpoofMode,
    pub spoof: SpoofSettings,
    pub network_auto_switch_enabled: bool,
    pub wifi_profile_id: Option<String>,
    pub ethernet_profile_id: Option<String>,
    pub ssid_profile_rules: BTreeMap<String, String>,
    pub preferred_transport_is_ethernet: bool,
    pub prefer_service_for_tun: bool,
    pub autostart_windows: bool,
    pub close_to_tray: bool,
    pub mini_widget_enabled: bool,
    pub mini_widget_pos: Option<[f32; 2]>,
    pub http_port: u16,
    pub socks_port: u16,
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            selected_subscription_id: STANDALONE_SUBSCRIPTION_ID.to_string(),
            selected_profile_id: None,
            tunnel_mode: TunnelMode::SystemProxy,
            routing_mode: RoutingMode::BypassRu,
            bypass_lan: true,
            tun_ipv6: false,
            tun_mtu: DEFAULT_TUN_MTU,
            tun_dns: vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()],
            wfp_leak_preset: WfpLeakPreset::DnsAndMisconfig,
            process_split_mode: ProcessSplitMode::BypassListed,
            process_list: Vec::new(),
            block_udp_443: true,
            custom_routing: CustomRouting::default(),
            unmerge_configs: false,
            hide_duplicate_profiles: false,
            servers_sort: ServersSort::Order,
            auto_ping_on_start: false,
            delay_test_url: DEFAULT_TEST_URL.to_string(),
            spoof_mode: SpoofMode::Happ,
            spoof: SpoofSettings::default(),
            network_auto_switch_enabled: false,
            wifi_profile_id: None,
            ethernet_profile_id: None,
            ssid_profile_rules: BTreeMap::new(),
            preferred_transport_is_ethernet: true,
            prefer_service_for_tun: true,
            autostart_windows: false,
            close_to_tray: true,
            mini_widget_enabled: false,
            mini_widget_pos: None,
            http_port: 10809,
            socks_port: 10808,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontChoice {
    GoogleSans,
    Inter,
    System,
}

impl Default for FontChoice {
    fn default() -> Self {
        Self::GoogleSans
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagStyle {
    Twemoji,
    Geometric,
    Text,
}

impl Default for FlagStyle {
    fn default() -> Self {
        Self::Twemoji
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DailyTrafficBucket {
    pub epoch_day: i64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrafficSample {
    pub ts_ms: i64,
    pub down_bps: u64,
    pub up_bps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LossSample {
    pub ts_ms: i64,
    pub lost: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme_mode: ThemeMode,
    pub amoled: bool,
    pub accent: Accent,
    pub custom_accent_hex: String,
    pub wallpaper_path: Option<String>,
    pub wallpaper_scrim: f32,
    pub frosted_glass: bool,
    pub blur_strength: f32,
    pub font_choice: FontChoice,
    pub flag_style: FlagStyle,
    pub language: UiLanguage,
    pub compact_server_list: bool,
    pub mask_addresses: bool,
    pub slow_animations: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            amoled: false,
            accent: Accent::Olive,
            custom_accent_hex: "#C8DA9B".to_string(),
            wallpaper_path: None,
            wallpaper_scrim: 0.62,
            frosted_glass: true,
            blur_strength: 12.0,
            font_choice: FontChoice::GoogleSans,
            flag_style: FlagStyle::Twemoji,
            language: UiLanguage::Ru,
            compact_server_list: false,
            mask_addresses: false,
            slow_animations: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppSettings {
    pub connection: ConnectionSettings,
    pub ui: UiSettings,
}

pub const PING_FAILED: i64 = -1;
pub const PING_MEASURING: i64 = -2;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WidgetTelemetry {
    pub down_bps: u64,
    pub up_bps: u64,
    /// `None` = never measured, `PING_FAILED` = -1, `PING_MEASURING` = -2, `>= 0` = ms.
    pub ping_ms: Option<i64>,
    pub speed_updated_at_ms: i64,
    pub ping_updated_at_ms: i64,
}

impl WidgetTelemetry {
    pub fn patch_speed(&mut self, down_bps: u64, up_bps: u64, now_ms: i64) {
        self.down_bps = down_bps;
        self.up_bps = up_bps;
        self.speed_updated_at_ms = now_ms;
    }

    pub fn patch_ping(&mut self, ping_ms: Option<i64>, now_ms: i64) {
        self.ping_ms = ping_ms;
        self.ping_updated_at_ms = now_ms;
    }

    pub fn reset(&mut self, now_ms: i64) {
        self.down_bps = 0;
        self.up_bps = 0;
        self.ping_ms = None;
        self.speed_updated_at_ms = now_ms;
        self.ping_updated_at_ms = now_ms;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WinInetSnapshot {
    pub proxy_enable: u32,
    pub proxy_server: Option<String>,
    pub proxy_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedWeakHostSend {
    pub interface_luid: u64,
    pub interface_alias: String,
    /// `2` = AF_INET, `23` = AF_INET6
    pub family: u16,
    pub original_weak_host_send: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RecoveryState {
    pub dirty_proxy: bool,
    pub wininet_backup: Option<WinInetSnapshot>,
    pub dirty_tun: bool,
    pub weak_host_send_backups: Vec<SavedWeakHostSend>,
    pub active_pid: Option<u32>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PingTier {
    None,
    Good,
    Medium,
    Bad,
}

pub fn ping_tier(delay_ms: Option<i64>) -> PingTier {
    match delay_ms {
        None | Some(PING_MEASURING) => PingTier::None,
        Some(d) if d < 0 => PingTier::Bad,
        Some(d) if d < 120 => PingTier::Good,
        Some(d) if d <= 300 => PingTier::Medium,
        Some(_) => PingTier::Bad,
    }
}

pub fn format_rate_bps(bytes_per_sec: u64) -> String {
    let bps = bytes_per_sec as f64;
    if bps < 1024.0 {
        format!("{bytes_per_sec} B/s")
    } else if bps < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bps / 1024.0)
    } else if bps < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} MB/s", bps / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB/s", bps / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_bytes_binary(bytes: i64) -> String {
    if bytes <= 0 {
        return "0 B".to_string();
    }
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: &[&str] = &["KiB", "MiB", "GiB", "TiB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    // First divide down once since we already checked bytes >= 1024
    let mut val2 = bytes as f64 / 1024.0;
    let mut u = 0usize;
    while val2 >= 1024.0 && u + 1 < UNITS.len() {
        val2 /= 1024.0;
        u += 1;
    }
    let _ = (val, idx);
    format!("{val2:.1} {}", UNITS[u])
}

#[allow(dead_code)]
fn _keep_btreeset(_: BTreeSet<String>) {}
