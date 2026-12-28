use crate::model::ConnectionSettings;
use serde::{Deserialize, Serialize};

pub const SEED_SETTLE_MILLIS: u64 = 500;
pub const DEBOUNCE_MILLIS: u64 = 3_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicalTransport {
    Wifi,
    Ethernet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkAdapterInfo {
    pub luid: u64,
    pub alias: String,
    pub description: String,
    pub if_type: u32,
    pub is_up: bool,
    pub has_default_gateway: bool,
    pub is_virtual_or_vpn: bool,
    pub ssid: Option<String>,
}

/// Pure classification for Windows IP Helper adapters, filtering out Wintun/VPN/virtual adapters.
pub fn classify_adapter(info: &NetworkAdapterInfo) -> Option<PhysicalTransport> {
    if !info.is_up || !info.has_default_gateway || info.is_virtual_or_vpn {
        return None;
    }
    let desc = info.description.to_ascii_lowercase();
    let alias = info.alias.to_ascii_lowercase();
    if is_virtual_name(&desc) || is_virtual_name(&alias) {
        return None;
    }
    // Windows NDIS IfType constants:
    // IF_TYPE_ETHERNET_CSMACD = 6
    // IF_TYPE_IEEE80211 = 71
    // IF_TYPE_SOFTWARE_LOOPBACK = 24
    // IF_TYPE_TUNNEL = 131
    match info.if_type {
        71 => Some(PhysicalTransport::Wifi),
        6 => Some(PhysicalTransport::Ethernet),
        _ => None,
    }
}

pub fn is_virtual_name(lower: &str) -> bool {
    const MARKERS: &[&str] = &[
        "wintun",
        "champy0",
        "chumpy0",
        "wireguard",
        "tap-windows",
        "tun",
        "hyper-v",
        "vethernet",
        "wsl",
        "docker",
        "vmware",
        "virtualbox",
        "loopback",
        "teredo",
        "isatap",
        "bluetooth",
        "miniport",
        "vpn",
        "zerotier",
        "tailscale",
        "hamachi",
        "radmin",
        "npcap",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveNetwork {
    pub transport: PhysicalTransport,
    pub ssid: Option<String>,
}

pub fn resolve_effective(
    adapters: &[NetworkAdapterInfo],
    prefer_ethernet: bool,
) -> Option<EffectiveNetwork> {
    let mut wifi: Option<EffectiveNetwork> = None;
    let mut eth: Option<EffectiveNetwork> = None;
    for a in adapters {
        match classify_adapter(a) {
            Some(PhysicalTransport::Wifi) if wifi.is_none() => {
                wifi = Some(EffectiveNetwork {
                    transport: PhysicalTransport::Wifi,
                    ssid: a.ssid.clone().filter(|s| !s.trim().is_empty()),
                });
            }
            Some(PhysicalTransport::Ethernet) if eth.is_none() => {
                eth = Some(EffectiveNetwork {
                    transport: PhysicalTransport::Ethernet,
                    ssid: None,
                });
            }
            _ => {}
        }
    }
    if prefer_ethernet {
        eth.or(wifi)
    } else {
        wifi.or(eth)
    }
}

pub fn target_profile_id(
    settings: &ConnectionSettings,
    effective: &EffectiveNetwork,
) -> Option<String> {
    if effective.transport == PhysicalTransport::Wifi {
        if let Some(ssid) = &effective.ssid {
            if let Some(id) = settings
                .ssid_profile_rules
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(ssid.trim()))
                .map(|(_, v)| v.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                return Some(id);
            }
        }
        return settings
            .wifi_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
    }
    settings
        .ethernet_profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn should_switch(
    enabled: bool,
    tunnel_up: bool,
    current_profile_id: Option<&str>,
    target_profile_id: Option<&str>,
) -> bool {
    let Some(target) = target_profile_id.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    enabled && tunnel_up && current_profile_id != Some(target)
}

/// Stateful debounce machine matching champy's 500ms seed settle and 3s debounce rules.
#[derive(Debug, Default)]
pub struct AutoSwitchDebouncer {
    started_at_ms: Option<i64>,
    last_effective: Option<EffectiveNetwork>,
    pending_target: Option<EffectiveNetwork>,
    pending_since_ms: Option<i64>,
}

impl AutoSwitchDebouncer {
    pub fn start(&mut self, now_ms: i64) {
        self.started_at_ms = Some(now_ms);
        self.last_effective = None;
        self.pending_target = None;
        self.pending_since_ms = None;
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    pub fn on_sample(&mut self, effective: Option<EffectiveNetwork>, now_ms: i64) {
        let started = self.started_at_ms.unwrap_or(now_ms);
        self.started_at_ms = Some(started);
        if now_ms.saturating_sub(started) < SEED_SETTLE_MILLIS as i64 {
            self.last_effective = effective;
            return;
        }
        let Some(eff) = effective else {
            self.pending_target = None;
            self.pending_since_ms = None;
            self.last_effective = None;
            return;
        };
        if self.last_effective.as_ref() == Some(&eff) {
            return;
        }
        self.last_effective = Some(eff.clone());
        self.pending_target = Some(eff);
        self.pending_since_ms = Some(now_ms);
    }

    pub fn poll_ready(&mut self, now_ms: i64) -> Option<EffectiveNetwork> {
        let since = self.pending_since_ms?;
        if now_ms.saturating_sub(since) >= DEBOUNCE_MILLIS as i64 {
            self.pending_since_ms = None;
            return self.pending_target.take();
        }
        None
    }

    pub fn pending(&self) -> Option<&EffectiveNetwork> {
        self.pending_target.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_adapter(if_type: u32, desc: &str, alias: &str, is_virtual: bool, ssid: Option<&str>) -> NetworkAdapterInfo {
        NetworkAdapterInfo {
            luid: 1,
            alias: alias.to_string(),
            description: desc.to_string(),
            if_type,
            is_up: true,
            has_default_gateway: true,
            is_virtual_or_vpn: is_virtual,
            ssid: ssid.map(str::to_string),
        }
    }

    #[test]
    fn filters_wintun_and_virtual_adapters() {
        assert_eq!(classify_adapter(&mk_adapter(6, "Champy Wintun Tunnel", "champy0", false, None)), None);
        assert_eq!(classify_adapter(&mk_adapter(6, "Hyper-V Virtual Ethernet Adapter", "vEthernet (WSL)", false, None)), None);
        assert_eq!(classify_adapter(&mk_adapter(131, "Teredo Tunneling", "Teredo", false, None)), None);
        assert_eq!(classify_adapter(&mk_adapter(71, "Intel Wi-Fi 6E", "Wi-Fi", false, Some("Home"))), Some(PhysicalTransport::Wifi));
        assert_eq!(classify_adapter(&mk_adapter(6, "Realtek PCIe GbE", "Ethernet", false, None)), Some(PhysicalTransport::Ethernet));
    }

    #[test]
    fn ssid_rule_overrides_wifi_default() {
        let mut s = ConnectionSettings::default();
        s.network_auto_switch_enabled = true;
        s.wifi_profile_id = Some("wifi-default".to_string());
        s.ssid_profile_rules.insert("Office5G".to_string(), "office-srv".to_string());
        let eff_office = EffectiveNetwork { transport: PhysicalTransport::Wifi, ssid: Some("office5g".to_string()) };
        let eff_home = EffectiveNetwork { transport: PhysicalTransport::Wifi, ssid: Some("Home".to_string()) };
        assert_eq!(target_profile_id(&s, &eff_office).as_deref(), Some("office-srv"));
        assert_eq!(target_profile_id(&s, &eff_home).as_deref(), Some("wifi-default"));
    }

    #[test]
    fn debouncer_respects_seed_settle_and_3s_debounce() {
        let mut d = AutoSwitchDebouncer::default();
        let wifi = EffectiveNetwork { transport: PhysicalTransport::Wifi, ssid: Some("Home".to_string()) };
        let eth = EffectiveNetwork { transport: PhysicalTransport::Ethernet, ssid: None };
        d.start(1_000);
        d.on_sample(Some(wifi.clone()), 1_200);
        assert_eq!(d.poll_ready(5_000), None);
        d.on_sample(Some(eth.clone()), 1_600);
        assert_eq!(d.poll_ready(4_599), None);
        assert_eq!(d.poll_ready(4_600), Some(eth));
    }
}
