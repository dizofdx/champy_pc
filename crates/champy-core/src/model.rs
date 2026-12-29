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
pub const SPEED_POLL_INTERVAL_MS: u64 = 2_500;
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
            Self::Disabled => "Весь трафик",
            Self::Global => "По подписке",
            Self::BypassRu => "Обход РФ",
            Self::BypassCn => "Обход Китая",
            Self::BypassIr => "Обход Ирана",
            Self::BypassAf => "Обход Афганистана",
            Self::BypassId => "Обход Индонезии",
            Self::BypassTr => "Обход Турции",
            Self::BypassBr => "Обход Бразилии",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Disabled => "All traffic",
            Self::Global => "Follow subscription",
            Self::BypassRu => "Bypass Russia",
            Self::BypassCn => "Bypass China",
            Self::BypassIr => "Bypass Iran",
            Self::BypassAf => "Bypass Afghanistan",
            Self::BypassId => "Bypass Indonesia",
            Self::BypassTr => "Bypass Turkey",
            Self::BypassBr => "Bypass Brazil",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BentoBlock {
    Subscription,
    Sparkline,
    QuickToggles,
    ExitIp,
    Session,
}

impl BentoBlock {
    pub const DEFAULT_ORDER: &'static [BentoBlock] = &[
        Self::Subscription,
        Self::Sparkline,
        Self::QuickToggles,
        Self::ExitIp,
        Self::Session,
    ];

    pub fn label(self, ru: bool) -> &'static str {
        match self {
            Self::Subscription => if ru { "Подписка" } else { "Subscription" },
            Self::Sparkline => if ru { "Спарклайн 60 с" } else { "60s sparkline" },
            Self::QuickToggles => if ru { "Быстрые тумблеры" } else { "Quick toggles" },
            Self::ExitIp => if ru { "Выходной IP" } else { "Exit IP" },
            Self::Session => if ru { "Текущая сессия" } else { "Current session" },
        }
    }
}

pub fn normalize_bento_order(raw: &[BentoBlock]) -> Vec<BentoBlock> {
    let mut out = Vec::with_capacity(BentoBlock::DEFAULT_ORDER.len());
    for b in raw {
        if !out.contains(b) {
            out.push(*b);
        }
    }
    for b in BentoBlock::DEFAULT_ORDER {
        if !out.contains(b) {
            out.push(*b);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeoDatabasePreset {
    XtlsOfficial,
    LoyalsoldierEnhanced,
    RunetfreedomRu,
}

impl Default for GeoDatabasePreset {
    fn default() -> Self {
        Self::XtlsOfficial
    }
}

impl GeoDatabasePreset {
    pub const ALL: &'static [GeoDatabasePreset] = &[
        Self::XtlsOfficial,
        Self::LoyalsoldierEnhanced,
        Self::RunetfreedomRu,
    ];

    pub fn label(self, ru: bool) -> &'static str {
        match self {
            Self::XtlsOfficial => if ru { "XTLS/Xray (официальный)" } else { "XTLS/Xray (official)" },
            Self::LoyalsoldierEnhanced => if ru { "Loyalsoldier (+ AdBlock)" } else { "Loyalsoldier (+ AdBlock)" },
            Self::RunetfreedomRu => if ru { "RunetFreedom (РФ + AdBlock)" } else { "RunetFreedom (RU + AdBlock)" },
        }
    }

    pub fn urls(self) -> (&'static str, &'static str, Option<&'static str>, Option<&'static str>) {
        match self {
            Self::XtlsOfficial => (
                "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat",
                "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geosite.dat",
                Some("https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat.sha256sum"),
                Some("https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geosite.dat.sha256sum"),
            ),
            Self::LoyalsoldierEnhanced => (
                "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat",
                "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geosite.dat",
                Some("https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat.sha256sum"),
                Some("https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geosite.dat.sha256sum"),
            ),
            Self::RunetfreedomRu => (
                "https://github.com/runetfreedom/russia-v2ray-rules-dat/releases/latest/download/geoip.dat",
                "https://github.com/runetfreedom/russia-v2ray-rules-dat/releases/latest/download/geosite.dat",
                Some("https://github.com/runetfreedom/russia-v2ray-rules-dat/releases/latest/download/geoip.dat.sha256sum"),
                Some("https://github.com/runetfreedom/russia-v2ray-rules-dat/releases/latest/download/geosite.dat.sha256sum"),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsPreset {
    Cloudflare,
    Google,
    Quad9,
    AdGuard,
    Custom,
}

impl DnsPreset {
    pub const ALL: &'static [DnsPreset] = &[
        Self::Cloudflare,
        Self::Google,
        Self::Quad9,
        Self::AdGuard,
        Self::Custom,
    ];

    pub fn label(self, ru: bool) -> &'static str {
        match self {
            Self::Cloudflare => "Cloudflare 1.1.1.1",
            Self::Google => "Google 8.8.8.8",
            Self::Quad9 => "Quad9 9.9.9.9",
            Self::AdGuard => "AdGuard DNS",
            Self::Custom => if ru { "Свой" } else { "Custom" },
        }
    }

    pub fn servers(self) -> &'static [&'static str] {
        match self {
            Self::Cloudflare => &["1.1.1.1", "1.0.0.1"],
            Self::Google => &["8.8.8.8", "8.8.4.4"],
            Self::Quad9 => &["9.9.9.9", "149.112.112.112"],
            Self::AdGuard => &["94.140.14.14", "94.140.15.15"],
            Self::Custom => &[],
        }
    }

    pub fn detect(servers: &[String]) -> Self {
        let joined: Vec<&str> = servers.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if joined == ["1.1.1.1", "8.8.8.8"] {
            return Self::Cloudflare;
        }
        for preset in [Self::Cloudflare, Self::Google, Self::Quad9, Self::AdGuard] {
            if joined == preset.servers() {
                return preset;
            }
        }
        Self::Custom
    }
}

/// Validates a single DNS entry: IPv4/IPv6, `localhost`, DoH (`https://...`), DoT (`tls://...`), or `quic://...`.
pub fn validate_dns_server(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() || t.len() > 256 || t.chars().any(char::is_whitespace) {
        return false;
    }
    if t.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if t.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("tls://") || lower.starts_with("quic://") {
        return url::Url::parse(t).is_ok_and(|u| u.host_str().is_some());
    }
    false
}

/// Returns true if `local_hour` (0..=23) falls in the scheduled light-theme window.
pub fn is_light_hour(local_hour: u8, light_start: u8, dark_start: u8) -> bool {
    let h = local_hour % 24;
    let ls = light_start % 24;
    let ds = dark_start % 24;
    if ls == ds {
        return false;
    }
    if ls < ds {
        h >= ls && h < ds
    } else {
        h >= ls || h < ds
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
    pub enable_fakedns: bool,
    pub kill_switch_enabled: bool,
    pub auto_connect_on_start: bool,
    pub auto_reconnect_on_resume: bool,
    pub geo_preset: GeoDatabasePreset,
    pub geo_auto_update: bool,
    pub geo_last_updated_ms: i64,
    pub check_updates_on_start: bool,
    pub last_update_check_ms: i64,
    pub hotkey_toggle_vpn: String,
    pub hotkey_fastest_server: String,
    pub desktop_notifications: bool,
    pub notified_expiry_keys: BTreeMap<String, i64>,
    pub last_used_profile_ids: Vec<String>,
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
            tun_dns: vec!["1.1.1.1".to_string(), "1.0.0.1".to_string()],
            enable_fakedns: false,
            kill_switch_enabled: false,
            auto_connect_on_start: false,
            auto_reconnect_on_resume: true,
            geo_preset: GeoDatabasePreset::XtlsOfficial,
            geo_auto_update: false,
            geo_last_updated_ms: 0,
            check_updates_on_start: false,
            last_update_check_ms: 0,
            hotkey_toggle_vpn: "Ctrl+Alt+V".to_string(),
            hotkey_fastest_server: "Ctrl+Alt+S".to_string(),
            desktop_notifications: true,
            notified_expiry_keys: BTreeMap::new(),
            last_used_profile_ids: Vec::new(),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMaterial {
    LiquidGlass,
    WindowsMica,
    WindowsAcrylic,
    SolidM3,
    Amoled,
}

impl Default for SurfaceMaterial {
    fn default() -> Self {
        Self::LiquidGlass
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NavStyle {
    Sidebar,
    Rail,
    BottomPill,
}

impl Default for NavStyle {
    fn default() -> Self {
        Self::Sidebar
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GreetingMode {
    Auto,
    Custom,
    Hidden,
}

impl Default for GreetingMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadingFontStyle {
    Serif,
    Sans,
}

impl Default for HeadingFontStyle {
    fn default() -> Self {
        Self::Serif
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconStyle {
    Color,
    Mono,
    Accent,
}

impl Default for IconStyle {
    fn default() -> Self {
        Self::Color
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperFit {
    Cover,
    Contain,
}

impl Default for WallpaperFit {
    fn default() -> Self {
        Self::Cover
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeBentoSettings {
    pub show_sparkline: bool,
    pub show_quick_toggles: bool,
    /// Opt-in: stays `false` by default for privacy; fetches strictly via active SOCKS5h proxy.
    pub show_exit_ip: bool,
    pub mask_exit_ip: bool,
    pub show_session: bool,
}

impl Default for HomeBentoSettings {
    fn default() -> Self {
        Self {
            show_sparkline: true,
            show_quick_toggles: true,
            show_exit_ip: false,
            mask_exit_ip: true,
            show_session: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    pub theme_mode: ThemeMode,
    pub amoled: bool,
    pub surface_material: SurfaceMaterial,
    pub nav_style: NavStyle,
    pub accent: Accent,
    pub custom_accent_hex: String,
    pub accent_saturation: f32,
    pub wallpaper_path: Option<String>,
    pub wallpaper_scrim: f32,
    pub wallpaper_fit: WallpaperFit,
    pub wallpaper_focal: [f32; 2],
    pub wallpaper_vignette: f32,
    pub wallpaper_palette: Vec<[u8; 3]>,
    pub wallpaper_palette_index: Option<u8>,
    pub frosted_glass: bool,
    pub blur_strength: f32,
    pub glass_opacity: f32,
    pub specular_highlight: bool,
    pub font_choice: FontChoice,
    pub heading_font_style: HeadingFontStyle,
    pub greeting_mode: GreetingMode,
    pub custom_greeting: String,
    pub ui_scale: f32,
    pub icon_style: IconStyle,
    pub flag_style: FlagStyle,
    pub language: UiLanguage,
    pub compact_server_list: bool,
    pub mask_addresses: bool,
    pub slow_animations: bool,
    pub home_bento: HomeBentoSettings,
    pub bento_order: Vec<BentoBlock>,
    pub wallpaper_slideshow_dir: Option<String>,
    pub wallpaper_slideshow_minutes: u32,
    pub theme_schedule_enabled: bool,
    pub theme_light_start_hour: u8,
    pub theme_dark_start_hour: u8,
    pub animated_tray_icon: bool,
    pub last_normal_window_size: Option<[f32; 2]>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            amoled: false,
            surface_material: SurfaceMaterial::LiquidGlass,
            nav_style: NavStyle::Sidebar,
            accent: Accent::Olive,
            custom_accent_hex: "#C8DA9B".to_string(),
            accent_saturation: 1.0,
            wallpaper_path: None,
            wallpaper_scrim: 0.62,
            wallpaper_fit: WallpaperFit::Cover,
            wallpaper_focal: [0.5, 0.5],
            wallpaper_vignette: 0.22,
            wallpaper_palette: Vec::new(),
            wallpaper_palette_index: None,
            frosted_glass: true,
            blur_strength: 12.0,
            glass_opacity: 0.86,
            specular_highlight: true,
            font_choice: FontChoice::GoogleSans,
            heading_font_style: HeadingFontStyle::Serif,
            greeting_mode: GreetingMode::Auto,
            custom_greeting: String::new(),
            ui_scale: 1.0,
            icon_style: IconStyle::Color,
            flag_style: FlagStyle::Twemoji,
            language: UiLanguage::Ru,
            compact_server_list: false,
            mask_addresses: false,
            slow_animations: false,
            home_bento: HomeBentoSettings::default(),
            bento_order: BentoBlock::DEFAULT_ORDER.to_vec(),
            wallpaper_slideshow_dir: None,
            wallpaper_slideshow_minutes: 15,
            theme_schedule_enabled: false,
            theme_light_start_hour: 8,
            theme_dark_start_hour: 20,
            animated_tray_icon: true,
            last_normal_window_size: None,
        }
    }
}

/// Strictly whitelisted shareable theme preset (`champy-theme:v1:<base64url>` or `.json`).
/// NEVER contains `wallpaper_path`, local filesystem paths, subscription URLs, HWIDs, or network config.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemePresetV1 {
    pub schema_version: u8,
    pub name: String,
    pub theme_mode: ThemeMode,
    pub surface_material: SurfaceMaterial,
    pub nav_style: NavStyle,
    pub accent: Accent,
    pub custom_accent_hex: String,
    pub accent_saturation: f32,
    pub wallpaper_scrim: f32,
    pub wallpaper_fit: WallpaperFit,
    pub wallpaper_vignette: f32,
    pub blur_strength: f32,
    pub glass_opacity: f32,
    pub specular_highlight: bool,
    pub font_choice: FontChoice,
    pub heading_font_style: HeadingFontStyle,
    pub ui_scale: f32,
    pub icon_style: IconStyle,
    pub flag_style: FlagStyle,
    pub compact_server_list: bool,
    pub slow_animations: bool,
}

impl Default for ThemePresetV1 {
    fn default() -> Self {
        Self::from_ui(&UiSettings::default(), "Chumpy Olive")
    }
}

impl ThemePresetV1 {
    pub const PREFIX: &'static str = "champy-theme:v1:";
    pub const MAX_IMPORT_BYTES: usize = 16 * 1024;

    pub fn from_ui(ui: &UiSettings, name: &str) -> Self {
        Self {
            schema_version: 1,
            name: sanitize_preset_name(name),
            theme_mode: ui.theme_mode,
            surface_material: ui.surface_material,
            nav_style: ui.nav_style,
            accent: ui.accent,
            custom_accent_hex: normalize_hex_color(&ui.custom_accent_hex),
            accent_saturation: ui.accent_saturation.clamp(0.0, 1.5),
            wallpaper_scrim: ui.wallpaper_scrim.clamp(0.25, 0.88),
            wallpaper_fit: ui.wallpaper_fit,
            wallpaper_vignette: ui.wallpaper_vignette.clamp(0.0, 0.90),
            blur_strength: ui.blur_strength.clamp(2.0, 24.0),
            glass_opacity: ui.glass_opacity.clamp(0.35, 0.98),
            specular_highlight: ui.specular_highlight,
            font_choice: ui.font_choice,
            heading_font_style: ui.heading_font_style,
            ui_scale: snap_ui_scale(ui.ui_scale),
            icon_style: ui.icon_style,
            flag_style: ui.flag_style,
            compact_server_list: ui.compact_server_list,
            slow_animations: ui.slow_animations,
        }
    }

    pub fn built_ins() -> Vec<ThemePresetV1> {
        vec![
            ThemePresetV1 {
                name: "Chumpy Olive".to_string(),
                theme_mode: ThemeMode::Dark,
                surface_material: SurfaceMaterial::LiquidGlass,
                accent: Accent::Olive,
                accent_saturation: 1.0,
                wallpaper_scrim: 0.62,
                blur_strength: 12.0,
                glass_opacity: 0.86,
                specular_highlight: true,
                wallpaper_vignette: 0.22,
                ..Self::default()
            },
            ThemePresetV1 {
                name: "Cyber Glass".to_string(),
                theme_mode: ThemeMode::Dark,
                surface_material: SurfaceMaterial::LiquidGlass,
                accent: Accent::Sky,
                custom_accent_hex: "#67D5FF".to_string(),
                accent_saturation: 1.25,
                wallpaper_scrim: 0.54,
                blur_strength: 16.0,
                glass_opacity: 0.72,
                specular_highlight: true,
                wallpaper_vignette: 0.36,
                ..Self::default()
            },
            ThemePresetV1 {
                name: "Mica Clean".to_string(),
                theme_mode: ThemeMode::System,
                surface_material: SurfaceMaterial::WindowsMica,
                accent: Accent::Adaptive,
                accent_saturation: 0.95,
                wallpaper_scrim: 0.65,
                blur_strength: 10.0,
                glass_opacity: 0.82,
                specular_highlight: true,
                wallpaper_vignette: 0.0,
                heading_font_style: HeadingFontStyle::Sans,
                ..Self::default()
            },
            ThemePresetV1 {
                name: "AMOLED Mono".to_string(),
                theme_mode: ThemeMode::Amoled,
                surface_material: SurfaceMaterial::Amoled,
                accent: Accent::Mono,
                accent_saturation: 0.0,
                wallpaper_scrim: 0.82,
                blur_strength: 8.0,
                glass_opacity: 0.94,
                specular_highlight: false,
                wallpaper_vignette: 0.0,
                icon_style: IconStyle::Mono,
                ..Self::default()
            },
        ]
    }

    pub fn apply_to(&self, ui: &mut UiSettings) {
        ui.theme_mode = self.theme_mode;
        ui.surface_material = self.surface_material;
        ui.amoled = self.surface_material == SurfaceMaterial::Amoled || self.theme_mode == ThemeMode::Amoled;
        ui.frosted_glass = self.surface_material == SurfaceMaterial::LiquidGlass;
        ui.nav_style = self.nav_style;
        ui.accent = self.accent;
        ui.custom_accent_hex = normalize_hex_color(&self.custom_accent_hex);
        ui.accent_saturation = self.accent_saturation.clamp(0.0, 1.5);
        ui.wallpaper_scrim = self.wallpaper_scrim.clamp(0.25, 0.88);
        ui.wallpaper_fit = self.wallpaper_fit;
        ui.wallpaper_vignette = self.wallpaper_vignette.clamp(0.0, 0.90);
        ui.blur_strength = self.blur_strength.clamp(2.0, 24.0);
        ui.glass_opacity = self.glass_opacity.clamp(0.35, 0.98);
        ui.specular_highlight = self.specular_highlight;
        ui.font_choice = self.font_choice;
        ui.heading_font_style = self.heading_font_style;
        ui.ui_scale = snap_ui_scale(self.ui_scale);
        ui.icon_style = self.icon_style;
        ui.flag_style = self.flag_style;
        ui.compact_server_list = self.compact_server_list;
        ui.slow_animations = self.slow_animations;
        ui.wallpaper_palette_index = None;
    }

    pub fn export_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.sanitized()).map_err(|e| format!("encode theme json: {e}"))
    }

    pub fn export_compact(&self) -> Result<String, String> {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        let json = serde_json::to_vec(&self.sanitized()).map_err(|e| format!("encode theme: {e}"))?;
        Ok(format!("{}{}", Self::PREFIX, URL_SAFE_NO_PAD.encode(json)))
    }

    pub fn import_from_str(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("Пустая строка темы".to_string());
        }
        if trimmed.len() > Self::MAX_IMPORT_BYTES {
            return Err("Файл или строка темы превышает лимит 16 КБ".to_string());
        }
        let json_bytes = if let Some(b64) = trimmed.strip_prefix(Self::PREFIX) {
            use base64::engine::general_purpose::URL_SAFE_NO_PAD;
            use base64::Engine;
            let bytes = URL_SAFE_NO_PAD
                .decode(b64.trim())
                .map_err(|_| "Некорректный формат строки champy-theme:v1:".to_string())?;
            if bytes.len() > Self::MAX_IMPORT_BYTES {
                return Err("Распакованный пресет превышает 16 КБ".to_string());
            }
            bytes
        } else {
            trimmed.as_bytes().to_vec()
        };
        let preset: ThemePresetV1 =
            serde_json::from_slice(&json_bytes).map_err(|e| format!("Некорректный JSON темы: {e}"))?;
        if preset.schema_version != 1 {
            return Err(format!("Неподдерживаемая версия схемы темы: {}", preset.schema_version));
        }
        Ok(preset.sanitized())
    }

    pub fn sanitized(&self) -> Self {
        Self {
            schema_version: 1,
            name: sanitize_preset_name(&self.name),
            theme_mode: self.theme_mode,
            surface_material: self.surface_material,
            nav_style: self.nav_style,
            accent: self.accent,
            custom_accent_hex: normalize_hex_color(&self.custom_accent_hex),
            accent_saturation: self.accent_saturation.clamp(0.0, 1.5),
            wallpaper_scrim: self.wallpaper_scrim.clamp(0.25, 0.88),
            wallpaper_fit: self.wallpaper_fit,
            wallpaper_vignette: self.wallpaper_vignette.clamp(0.0, 0.90),
            blur_strength: self.blur_strength.clamp(2.0, 24.0),
            glass_opacity: self.glass_opacity.clamp(0.35, 0.98),
            specular_highlight: self.specular_highlight,
            font_choice: self.font_choice,
            heading_font_style: self.heading_font_style,
            ui_scale: snap_ui_scale(self.ui_scale),
            icon_style: self.icon_style,
            flag_style: self.flag_style,
            compact_server_list: self.compact_server_list,
            slow_animations: self.slow_animations,
        }
    }
}

pub fn snap_ui_scale(scale: f32) -> f32 {
    if scale < 0.95 {
        0.9
    } else if scale > 1.05 {
        1.1
    } else {
        1.0
    }
}

pub fn normalize_hex_color(raw: &str) -> String {
    let cleaned = raw.trim().trim_start_matches('#');
    if cleaned.len() == 6 && cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{}", cleaned.to_ascii_uppercase())
    } else {
        "#C8DA9B".to_string()
    }
}

fn sanitize_preset_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect();
    let t = clean.trim();
    if t.is_empty() {
        "Custom Theme".to_string()
    } else {
        t.to_string()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ExitIpInfo {
    pub ip: String,
    pub country_code: Option<String>,
    pub country: Option<String>,
    pub city: Option<String>,
    pub fetched_at_ms: i64,
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn theme_preset_roundtrip_and_sanitization() {
        let mut ui = UiSettings::default();
        ui.wallpaper_path = Some(r"C:\secret\user\wall.png".to_string());
        ui.accent_saturation = 9.0;
        ui.glass_opacity = 0.01;
        ui.blur_strength = 999.0;
        ui.custom_accent_hex = "not-a-color".to_string();
        ui.ui_scale = 1.4;

        let preset = ThemePresetV1::from_ui(&ui, "Test\nTheme\tName");
        let compact = preset.export_compact().expect("compact export");
        assert!(compact.starts_with(ThemePresetV1::PREFIX));
        assert!(!compact.contains("wall.png"));

        let imported = ThemePresetV1::import_from_str(&compact).expect("import compact");
        assert_eq!(imported.schema_version, 1);
        assert_eq!(imported.accent_saturation, 1.5);
        assert_eq!(imported.glass_opacity, 0.35);
        assert_eq!(imported.blur_strength, 24.0);
        assert_eq!(imported.custom_accent_hex, "#C8DA9B");
        assert_eq!(imported.ui_scale, 1.1);
        assert!(!imported.name.contains('\n'));

        let mut target = UiSettings::default();
        target.wallpaper_path = Some("keep_local.png".to_string());
        imported.apply_to(&mut target);
        assert_eq!(target.wallpaper_path.as_deref(), Some("keep_local.png"));
    }

    #[test]
    fn theme_preset_rejects_bad_version_and_oversize() {
        assert!(ThemePresetV1::import_from_str(r#"{"schema_version": 99}"#).is_err());
        let big = "a".repeat(ThemePresetV1::MAX_IMPORT_BYTES + 10);
        assert!(ThemePresetV1::import_from_str(&big).is_err());
    }

    #[test]
    fn routing_labels_have_no_raw_bypass_codes() {
        for mode in RoutingMode::ALL {
            assert!(!mode.label_ru().contains("BYPASS_"));
            assert!(!mode.label_en().contains("BYPASS_"));
        }
    }

    #[test]
    fn dns_validation_and_presets() {
        assert!(validate_dns_server("1.1.1.1"));
        assert!(validate_dns_server("2606:4700:4700::1111"));
        assert!(validate_dns_server("https://dns.quad9.net/dns-query"));
        assert!(validate_dns_server("tls://dns.adguard.com"));
        assert!(!validate_dns_server("not a dns"));
        assert!(!validate_dns_server("ftp://1.1.1.1"));
        assert_eq!(
            DnsPreset::detect(&["1.1.1.1".into(), "1.0.0.1".into()]),
            DnsPreset::Cloudflare
        );
        assert_eq!(
            DnsPreset::detect(&["1.1.1.1".into(), "8.8.8.8".into()]),
            DnsPreset::Cloudflare
        );
        assert_eq!(
            DnsPreset::detect(&["9.9.9.10".into()]),
            DnsPreset::Custom
        );
    }

    #[test]
    fn theme_schedule_and_bento_order_normalize() {
        assert!(is_light_hour(10, 8, 20));
        assert!(!is_light_hour(22, 8, 20));
        assert!(is_light_hour(23, 22, 6));
        assert!(!is_light_hour(12, 22, 6));

        let order = normalize_bento_order(&[BentoBlock::Session, BentoBlock::Session, BentoBlock::ExitIp]);
        assert_eq!(order.len(), BentoBlock::DEFAULT_ORDER.len());
        assert_eq!(order[0], BentoBlock::Session);
        assert_eq!(order[1], BentoBlock::ExitIp);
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
pub struct TunnelTelemetry {
    pub down_bps: u64,
    pub up_bps: u64,
    /// `None` = never measured, `PING_FAILED` = -1, `PING_MEASURING` = -2, `>= 0` = ms.
    pub ping_ms: Option<i64>,
    pub speed_updated_at_ms: i64,
    pub ping_updated_at_ms: i64,
}

impl TunnelTelemetry {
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
