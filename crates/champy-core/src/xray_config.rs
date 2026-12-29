use crate::geodata::GeodataSources;
use crate::link_utils::{ipv6_brackets, normalize_windows_process_entry};
use crate::model::{
    ConnectionSettings, ProcessSplitMode, Profile, ProfileType, RoutingMode, TunnelMode,
    WfpLeakPreset, DEFAULT_TUN_DESC, DEFAULT_TUN_MTU, DEFAULT_TUN_NAME,
};
use serde_json::{json, Map, Value};

pub const PROXY_TAG: &str = "proxy";
pub const DIRECT_TAG: &str = "direct";
pub const BLOCK_TAG: &str = "block";
pub const API_TAG: &str = "api";
pub const HTTP_TAG: &str = "http-in";
pub const SOCKS_TAG: &str = "socks-in";
pub const TUN_TAG: &str = "tun-in";
pub const BALANCER_TAG: &str = "balancer";
const USER_LEVEL: u32 = 8;
const OBSERVATORY_PROBE_INTERVAL: &str = "1m";

#[derive(Debug, thiserror::Error)]
pub enum ConfigBuildError {
    #[error("NaiveProxy is not supported by Xray-core")]
    UnsupportedNaive,
    #[error("Legacy HTTP/2 (h2) transport was removed from Xray-core")]
    UnsupportedH2,
    #[error("Balancer has no usable member servers")]
    EmptyBalancer,
    #[error("Invalid profile endpoint")]
    InvalidEndpoint,
}

pub struct BuiltXrayConfig {
    pub json: String,
    pub http_port: u16,
    pub socks_port: u16,
    pub api_port: u16,
    pub tun_enabled: bool,
}

pub fn build_full(
    profile: &Profile,
    members: &[Profile],
    settings: &ConnectionSettings,
    http_port: u16,
    socks_port: u16,
    api_port: u16,
    ipv6_disabled_in_registry: bool,
) -> Result<BuiltXrayConfig, ConfigBuildError> {
    if profile.profile_type == ProfileType::Naive {
        return Err(ConfigBuildError::UnsupportedNaive);
    }
    let is_balancer = profile.profile_type == ProfileType::Balancer;
    if is_balancer && members.is_empty() {
        return Err(ConfigBuildError::EmptyBalancer);
    }

    let strategy = if profile.balancer_strategy.trim().is_empty() {
        "random".to_string()
    } else {
        profile.balancer_strategy.to_ascii_lowercase()
    };
    let tun_enabled = settings.tunnel_mode == TunnelMode::Tun;

    let use_fakedns = settings.enable_fakedns;
    let mut inbounds = vec![
        // Windows WinINet System Proxy requires a dedicated HTTP inbound (Xray has no `mixed` inbound).
        json!({
            "tag": HTTP_TAG,
            "listen": "127.0.0.1",
            "port": http_port,
            "protocol": "http",
            "settings": {
                "allowTransparent": false,
                "userLevel": USER_LEVEL
            },
            "sniffing": sniffing_obj(use_fakedns)
        }),
        json!({
            "tag": SOCKS_TAG,
            "listen": "127.0.0.1",
            "port": socks_port,
            "protocol": "socks",
            "settings": {
                "auth": "noauth",
                "udp": true,
                "userLevel": USER_LEVEL
            },
            "sniffing": sniffing_obj(use_fakedns)
        }),
    ];

    let validated_dns: Vec<String> = settings
        .tun_dns
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| crate::model::validate_dns_server(s))
        .collect();
    let tun_ip_dns: Vec<String> = {
        let ips: Vec<String> = validated_dns
            .iter()
            .filter(|s| s.parse::<std::net::IpAddr>().is_ok())
            .cloned()
            .collect();
        if ips.is_empty() {
            vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()]
        } else {
            ips
        }
    };

    if tun_enabled {
        let mut routing_table = vec!["0.0.0.0/0".to_string()];
        let use_ipv6 = settings.tun_ipv6 && !ipv6_disabled_in_registry;
        if use_ipv6 {
            routing_table.push("::/0".to_string());
        }
        let mut gateway = vec!["10.89.0.1/30".to_string()];
        if use_ipv6 {
            gateway.push("fc00:89::1/64".to_string());
        }
        let mut tun_settings = Map::new();
        tun_settings.insert("name".to_string(), json!(DEFAULT_TUN_NAME));
        tun_settings.insert("desc".to_string(), json!(DEFAULT_TUN_DESC));
        tun_settings.insert("mtu".to_string(), json!(if settings.tun_mtu >= 1200 { settings.tun_mtu } else { DEFAULT_TUN_MTU }));
        tun_settings.insert("gateway".to_string(), json!(gateway));
        tun_settings.insert("dns".to_string(), json!(tun_ip_dns));
        tun_settings.insert("userLevel".to_string(), json!(USER_LEVEL));
        tun_settings.insert("autoSystemRoutingTable".to_string(), json!(routing_table));
        tun_settings.insert("autoOutboundsInterface".to_string(), json!("auto"));

        // WFP block leak presets ALWAYS require `autoSystemRoutingTable` and `dns` (both set above).
        let wfp: Vec<&str> = match settings.wfp_leak_preset {
            WfpLeakPreset::Off => Vec::new(),
            WfpLeakPreset::DnsAndMisconfig => vec!["dns", "misconfigtun"],
            WfpLeakPreset::AllExceptLan => vec!["allexceptlan", "misconfigtun"],
        };
        if !wfp.is_empty() {
            tun_settings.insert("autoSystemWfpBlockLeak".to_string(), json!(wfp));
        }

        inbounds.push(json!({
            "tag": TUN_TAG,
            "protocol": "tun",
            "settings": Value::Object(tun_settings),
            "sniffing": sniffing_obj(use_fakedns)
        }));
    }

    let mut outbounds = Vec::new();
    if is_balancer {
        for (idx, m) in members.iter().enumerate() {
            outbounds.push(build_outbound(m, &member_tag(idx))?);
        }
    } else {
        outbounds.push(build_outbound(profile, PROXY_TAG)?);
    }
    outbounds.push(json!({
        "tag": DIRECT_TAG,
        "protocol": "freedom",
        "streamSettings": {
            "sockopt": { "domainStrategy": "UseIP" }
        }
    }));
    outbounds.push(json!({
        "tag": BLOCK_TAG,
        "protocol": "blackhole",
        "settings": { "response": { "type": "http" } }
    }));

    let routing = build_routing(profile, settings, is_balancer, &strategy);

    // Build DNS servers list honoring user presets/DoH/DoT and optional FakeDNS.
    // Keep external servers first when TUN WFP DNS protection is active so DNS never loops.
    let mut dns_servers: Vec<Value> = Vec::new();
    if use_fakedns {
        // FakeDNS sits first, while LAN and bypassed regions keep real direct DNS rules.
        dns_servers.push(json!("fakedns"));
    }
    if !(tun_enabled && settings.wfp_leak_preset != WfpLeakPreset::Off) && !use_fakedns {
        dns_servers.push(json!("localhost"));
    }
    if validated_dns.is_empty() {
        dns_servers.push(json!("1.1.1.1"));
        dns_servers.push(json!("8.8.8.8"));
    } else {
        for srv in &validated_dns {
            dns_servers.push(json!(srv));
        }
    }
    let dns_list = Value::Array(dns_servers);

    let mut root = json!({
        "stats": {},
        "log": {
            "access": "none",
            "loglevel": "warning"
        },
        "api": {
            "tag": API_TAG,
            "listen": format!("127.0.0.1:{api_port}"),
            "services": ["StatsService", "HandlerService"]
        },
        "policy": {
            "levels": {
                "8": {
                    "handshake": 4,
                    "connIdle": 300,
                    "uplinkOnly": 1,
                    "downlinkOnly": 1
                }
            },
            "system": {
                "statsOutboundUplink": true,
                "statsOutboundDownlink": true
            }
        },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": routing,
        "dns": {
            "hosts": {},
            "servers": dns_list
        }
    });

    if use_fakedns {
        if let Some(obj) = root.as_object_mut() {
            obj.insert(
                "fakedns".to_string(),
                json!([{
                    "ipPool": "198.18.0.0/15",
                    "poolSize": 65535
                }]),
            );
        }
    }

    if is_balancer && matches!(strategy.as_str(), "leastping" | "leastload") {
        let probe_url = if settings.delay_test_url.trim().is_empty() {
            crate::model::DEFAULT_TEST_URL
        } else {
            settings.delay_test_url.trim()
        };
        if let Some(obj) = root.as_object_mut() {
            obj.insert(
                "observatory".to_string(),
                json!({
                    "subjectSelector": [PROXY_TAG],
                    "probeURL": probe_url,
                    "probeInterval": OBSERVATORY_PROBE_INTERVAL,
                    "enableConcurrency": true
                }),
            );
        }
    }

    Ok(BuiltXrayConfig {
        json: serde_json::to_string_pretty(&root).unwrap_or_default(),
        http_port,
        socks_port,
        api_port,
        tun_enabled,
    })
}

/// Builds a single multi-inbound / multi-outbound probe config for bulk `#DIR` pings when TUN is inactive.
/// Each `(tag, port, profile)` maps 1:1 to a dedicated loopback HTTP inbound -> outbound pair.
pub fn build_probe_config(entries: &[(String, u16, &Profile)]) -> Result<String, ConfigBuildError> {
    let mut inbounds = Vec::with_capacity(entries.len());
    let mut outbounds = Vec::with_capacity(entries.len() + 1);
    let mut rules = Vec::with_capacity(entries.len());

    for (tag, port, profile) in entries {
        if profile.profile_type == ProfileType::Naive {
            return Err(ConfigBuildError::UnsupportedNaive);
        }
        let in_tag = format!("probe-in-{tag}");
        let out_tag = format!("probe-out-{tag}");
        inbounds.push(json!({
            "tag": in_tag,
            "listen": "127.0.0.1",
            "port": port,
            "protocol": "http",
            "settings": { "allowTransparent": false }
        }));
        outbounds.push(build_outbound(profile, &out_tag)?);
        rules.push(json!({
            "type": "field",
            "inboundTag": [in_tag],
            "outboundTag": out_tag
        }));
    }
    outbounds.push(json!({
        "tag": DIRECT_TAG,
        "protocol": "freedom"
    }));

    Ok(serde_json::to_string(&json!({
        "log": { "access": "none", "loglevel": "error" },
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": {
            "domainStrategy": "AsIs",
            "rules": rules
        }
    }))
    .unwrap_or_default())
}

pub fn build_outbound(profile: &Profile, tag: &str) -> Result<Value, ConfigBuildError> {
    if profile.profile_type == ProfileType::Naive {
        return Err(ConfigBuildError::UnsupportedNaive);
    }
    let Some(protocol) = profile.profile_type.xray_protocol() else {
        return Err(ConfigBuildError::EmptyBalancer);
    };
    if profile.server.trim().is_empty() || profile.server_port == 0 {
        return Err(ConfigBuildError::InvalidEndpoint);
    }
    let net_lower = profile.network.to_ascii_lowercase();
    if net_lower == "http" || net_lower == "h2" {
        return Err(ConfigBuildError::UnsupportedH2);
    }

    let settings = build_outbound_settings(profile)?;
    let mut ob = Map::new();
    ob.insert("tag".to_string(), json!(tag));
    ob.insert("protocol".to_string(), json!(protocol));
    ob.insert("settings".to_string(), settings);
    if profile.profile_type != ProfileType::Wireguard {
        if let Some(stream) = build_stream_settings(profile)? {
            ob.insert("streamSettings".to_string(), stream);
        }
    }
    Ok(Value::Object(ob))
}

fn build_outbound_settings(p: &Profile) -> Result<Value, ConfigBuildError> {
    let host = ipv6_brackets(&p.server);
    let val = match p.profile_type {
        ProfileType::Vmess => json!({
            "address": host,
            "port": p.server_port,
            "id": p.password,
            "security": if p.method.is_empty() { "auto" } else { &p.method },
            "level": USER_LEVEL
        }),
        ProfileType::Vless => {
            let mut m = Map::new();
            m.insert("address".to_string(), json!(host));
            m.insert("port".to_string(), json!(p.server_port));
            m.insert("id".to_string(), json!(p.password));
            m.insert("encryption".to_string(), json!(if p.method.is_empty() { "none" } else { &p.method }));
            if !p.flow.is_empty() {
                m.insert("flow".to_string(), json!(p.flow));
            }
            m.insert("level".to_string(), json!(USER_LEVEL));
            Value::Object(m)
        }
        ProfileType::Trojan => {
            let mut m = Map::new();
            m.insert("address".to_string(), json!(host));
            m.insert("port".to_string(), json!(p.server_port));
            m.insert("password".to_string(), json!(p.password));
            if !p.flow.is_empty() {
                m.insert("flow".to_string(), json!(p.flow));
            }
            m.insert("level".to_string(), json!(USER_LEVEL));
            Value::Object(m)
        }
        ProfileType::Shadowsocks => json!({
            "address": host,
            "port": p.server_port,
            "method": p.method,
            "password": p.password,
            "level": USER_LEVEL
        }),
        ProfileType::Socks | ProfileType::Http => {
            let mut m = Map::new();
            m.insert("address".to_string(), json!(host));
            m.insert("port".to_string(), json!(p.server_port));
            if !p.username.is_empty() {
                m.insert("user".to_string(), json!(p.username));
            }
            if !p.password.is_empty() {
                m.insert("pass".to_string(), json!(p.password));
            }
            m.insert("level".to_string(), json!(USER_LEVEL));
            Value::Object(m)
        }
        ProfileType::Hysteria2 => json!({
            "version": 2,
            "address": host,
            "port": p.server_port
        }),
        ProfileType::Wireguard => {
            let addrs: Vec<String> = p
                .wg_local_address
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let mut peer = json!({
                "publicKey": p.public_key,
                "endpoint": format!("{host}:{}", p.server_port),
                "keepAlive": 0
            });
            if !p.wg_preshared_key.is_empty() {
                peer.as_object_mut()
                    .unwrap()
                    .insert("preSharedKey".to_string(), json!(p.wg_preshared_key));
            }
            let mut wg = Map::new();
            wg.insert("secretKey".to_string(), json!(p.wg_secret_key));
            wg.insert("address".to_string(), json!(addrs));
            wg.insert("peers".to_string(), json!([peer]));
            wg.insert("mtu".to_string(), json!(if p.wg_mtu > 0 { p.wg_mtu } else { 1420 }));
            let reserved: Vec<u8> = p
                .wg_reserved
                .split(',')
                .filter_map(|s| s.trim().parse::<u8>().ok())
                .collect();
            if reserved.len() == 3 {
                wg.insert("reserved".to_string(), json!(reserved));
            }
            wg.insert("remoteDNS".to_string(), json!(["1.1.1.1", "8.8.8.8"]));
            Value::Object(wg)
        }
        ProfileType::Balancer => return Err(ConfigBuildError::EmptyBalancer),
        ProfileType::Naive => return Err(ConfigBuildError::UnsupportedNaive),
    };
    Ok(val)
}

fn build_stream_settings(p: &Profile) -> Result<Option<Value>, ConfigBuildError> {
    let network = if p.profile_type == ProfileType::Hysteria2 {
        "hysteria".to_string()
    } else if p.network.is_empty() {
        "tcp".to_string()
    } else {
        p.network.to_ascii_lowercase()
    };
    if network == "http" || network == "h2" {
        return Err(ConfigBuildError::UnsupportedH2);
    }

    let mut stream = Map::new();
    stream.insert("network".to_string(), json!(network));

    match p.security.to_ascii_lowercase().as_str() {
        "tls" => {
            stream.insert("security".to_string(), json!("tls"));
            stream.insert("tlsSettings".to_string(), build_tls_settings(p));
        }
        "reality" => {
            stream.insert("security".to_string(), json!("reality"));
            stream.insert("realitySettings".to_string(), build_reality_settings(p));
        }
        _ => {}
    }

    if let Some((key, val)) = build_transport_settings(p, &network) {
        stream.insert(key.to_string(), val);
    }

    if p.profile_type == ProfileType::Hysteria2 || network == "hysteria" {
        stream.insert(
            "hysteriaSettings".to_string(),
            json!({
                "version": 2,
                "auth": p.password
            }),
        );
        if let Some(fm) = build_finalmask(p) {
            stream.insert("finalmask".to_string(), fm);
        }
    }

    if stream.len() > 1 || !matches!(network.as_str(), "tcp" | "raw") {
        Ok(Some(Value::Object(stream)))
    } else {
        Ok(None)
    }
}

fn build_tls_settings(p: &Profile) -> Value {
    let mut tls = Map::new();
    let sni = if !p.sni.is_empty() {
        p.sni.clone()
    } else {
        p.host.split(',').next().unwrap_or("").trim().to_string()
    };
    if !sni.is_empty() {
        tls.insert("serverName".to_string(), json!(sni));
    }
    if p.allow_insecure {
        tls.insert("allowInsecure".to_string(), json!(true));
    }
    if let Some(cert) = &p.tls_trust_cert {
        let lines: Vec<&str> = cert.lines().collect();
        tls.insert("disableSystemRoot".to_string(), json!(true));
        tls.insert(
            "certificates".to_string(),
            json!([{ "usage": "verify", "certificate": lines }]),
        );
    }
    if !p.fingerprint.is_empty() {
        tls.insert("fingerprint".to_string(), json!(p.fingerprint));
    }
    let alpn: Vec<&str> = p
        .alpn
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !alpn.is_empty() {
        tls.insert("alpn".to_string(), json!(alpn));
    } else if p.profile_type == ProfileType::Hysteria2 || p.network == "hysteria" {
        tls.insert("alpn".to_string(), json!(["h3"]));
    }
    Value::Object(tls)
}

fn build_reality_settings(p: &Profile) -> Value {
    let mut r = Map::new();
    if !p.sni.is_empty() {
        r.insert("serverName".to_string(), json!(p.sni));
    }
    if !p.fingerprint.is_empty() {
        r.insert("fingerprint".to_string(), json!(p.fingerprint));
    }
    r.insert("publicKey".to_string(), json!(p.public_key));
    if !p.short_id.is_empty() {
        r.insert("shortId".to_string(), json!(p.short_id));
    }
    if !p.spider_x.is_empty() {
        r.insert("spiderX".to_string(), json!(p.spider_x));
    }
    r.insert("show".to_string(), json!(false));
    Value::Object(r)
}

fn build_transport_settings(p: &Profile, network: &str) -> Option<(&'static str, Value)> {
    match network {
        "tcp" | "raw" if p.header_type == "http" => {
            let hosts: Vec<&str> = p
                .host
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let mut req = json!({
                "path": [if p.path.is_empty() { "/" } else { &p.path }]
            });
            if !hosts.is_empty() {
                req.as_object_mut()
                    .unwrap()
                    .insert("headers".to_string(), json!({ "Host": hosts }));
            }
            Some(("tcpSettings", json!({ "header": { "type": "http", "request": req } })))
        }
        "kcp" | "mkcp" => {
            let mut m = json!({
                "header": { "type": if p.header_type.is_empty() { "none" } else { &p.header_type } }
            });
            if !p.seed.is_empty() {
                m.as_object_mut().unwrap().insert("seed".to_string(), json!(p.seed));
            }
            Some(("kcpSettings", m))
        }
        "ws" | "websocket" => {
            let mut m = json!({ "path": p.path });
            if !p.host.is_empty() {
                m.as_object_mut().unwrap().insert("host".to_string(), json!(p.host));
            }
            Some(("wsSettings", m))
        }
        "httpupgrade" => {
            let mut m = json!({ "path": p.path });
            if !p.host.is_empty() {
                m.as_object_mut().unwrap().insert("host".to_string(), json!(p.host));
            }
            Some(("httpupgradeSettings", m))
        }
        "grpc" => {
            let mut m = json!({ "serviceName": p.service_name });
            if !p.authority.is_empty() {
                m.as_object_mut().unwrap().insert("authority".to_string(), json!(p.authority));
            }
            if p.mode == "multi" {
                m.as_object_mut().unwrap().insert("multiMode".to_string(), json!(true));
            }
            Some(("grpcSettings", m))
        }
        "xhttp" | "splithttp" => {
            let mut m = json!({
                "path": p.path,
                "mode": if p.mode.is_empty() { "auto" } else { &p.mode }
            });
            if !p.host.is_empty() {
                m.as_object_mut().unwrap().insert("host".to_string(), json!(p.host));
            }
            if let Some(extra) = p.xhttp_extra.as_deref() {
                if let Ok(parsed) = serde_json::from_str::<Value>(extra) {
                    m.as_object_mut().unwrap().insert("extra".to_string(), parsed);
                }
            }
            Some(("xhttpSettings", m))
        }
        _ => None,
    }
}

fn build_finalmask(p: &Profile) -> Option<Value> {
    let mut udp = Vec::new();
    if !p.obfs_password.is_empty() {
        udp.push(json!({
            "type": "salamander",
            "settings": { "password": p.obfs_password }
        }));
    }
    if !p.port_hopping.is_empty() {
        let interval = if p.port_hopping_interval.trim().is_empty() {
            "30"
        } else {
            p.port_hopping_interval.trim()
        };
        udp.push(json!({
            "type": "udphop",
            "settings": {
                "mode": "intervalremote",
                "interval": interval,
                "remotePorts": p.port_hopping
            }
        }));
    }
    if udp.is_empty() && p.hysteria_up_mbps.is_none() && p.hysteria_down_mbps.is_none() {
        return None;
    }
    let mut fm = Map::new();
    if !udp.is_empty() {
        fm.insert("udp".to_string(), json!(udp));
    }
    if p.hysteria_up_mbps.is_some() || p.hysteria_down_mbps.is_some() {
        let mut qp = Map::new();
        qp.insert("congestion".to_string(), json!("brutal"));
        if let Some(up) = p.hysteria_up_mbps {
            qp.insert("brutalUp".to_string(), json!(format!("{up} mbps")));
        }
        if let Some(down) = p.hysteria_down_mbps {
            qp.insert("brutalDown".to_string(), json!(format!("{down} mbps")));
        }
        fm.insert("quicParams".to_string(), Value::Object(qp));
    }
    Some(Value::Object(fm))
}

fn build_routing(
    profile: &Profile,
    settings: &ConnectionSettings,
    balanced: bool,
    strategy: &str,
) -> Value {
    let mut rules = Vec::new();

    // Always route internal loopback API inbound cleanly to API tag
    rules.push(json!({
        "type": "field",
        "inboundTag": [API_TAG],
        "outboundTag": API_TAG
    }));

    // Windows process split-tunneling (only active when list non-empty and mode != Off)
    let normalized_procs: Vec<String> = settings
        .process_list
        .iter()
        .filter_map(|e| normalize_windows_process_entry(e))
        .collect();
    if !normalized_procs.is_empty() {
        match settings.process_split_mode {
            ProcessSplitMode::Off => {}
            ProcessSplitMode::BypassListed => {
                rules.push(json!({
                    "type": "field",
                    "process": normalized_procs,
                    "outboundTag": DIRECT_TAG
                }));
            }
            ProcessSplitMode::ProxyOnlyListed => {
                let mut rule = json!({
                    "type": "field",
                    "process": normalized_procs
                });
                set_target(&mut rule, balanced, Some(PROXY_TAG));
                rules.push(rule);
                rules.push(json!({
                    "type": "field",
                    "network": "tcp,udp",
                    "outboundTag": DIRECT_TAG
                }));
                return wrap_routing(rules, balanced, strategy);
            }
        }
    }

    if settings.custom_routing.enabled {
        for stage in &settings.custom_routing.stage_order {
            let (entries, tag) = match stage {
                crate::model::CustomRouteStage::Blocked => (&settings.custom_routing.blocked, BLOCK_TAG),
                crate::model::CustomRouteStage::Direct => (&settings.custom_routing.direct, DIRECT_TAG),
                crate::model::CustomRouteStage::Proxy => (&settings.custom_routing.proxy, PROXY_TAG),
            };
            rules.extend(custom_route_rules(
                entries,
                tag,
                balanced && matches!(stage, crate::model::CustomRouteStage::Proxy),
            ));
        }
        let mut catch_all = json!({ "type": "field", "network": "tcp,udp" });
        set_target(&mut catch_all, balanced, Some(PROXY_TAG));
        rules.push(catch_all);
        return wrap_routing(rules, balanced, strategy);
    }

    let effective_mode = if settings.routing_mode == RoutingMode::Global && profile.routing_rules.trim().is_empty() {
        RoutingMode::Disabled
    } else {
        settings.routing_mode
    };

    if settings.bypass_lan {
        rules.push(json!({
            "type": "field",
            "ip": ["geoip:private"],
            "outboundTag": DIRECT_TAG
        }));
        rules.push(json!({
            "type": "field",
            "domain": ["geosite:private"],
            "outboundTag": DIRECT_TAG
        }));
    }

    if let Some(region) = effective_mode.region() {
        rules.push(json!({
            "type": "field",
            "protocol": ["bittorrent"],
            "outboundTag": DIRECT_TAG
        }));
        let mut domains = Vec::new();
        match region {
            "ru" => domains.push("geosite:category-ru".to_string()),
            "ir" => domains.push("geosite:category-ir".to_string()),
            "cn" => domains.push("geosite:cn".to_string()),
            _ => {}
        }
        domains.push(format!("domain:{region}"));
        rules.push(json!({
            "type": "field",
            "domain": domains,
            "outboundTag": DIRECT_TAG
        }));
        rules.push(json!({
            "type": "field",
            "ip": [format!("geoip:{region}")],
            "outboundTag": DIRECT_TAG
        }));
    }

    if effective_mode != RoutingMode::Disabled {
        if settings.block_udp_443 {
            rules.push(json!({
                "type": "field",
                "port": "443",
                "network": "udp",
                "outboundTag": BLOCK_TAG
            }));
        }
        if settings.routing_mode == RoutingMode::Global && !profile.routing_rules.trim().is_empty() {
            for r in rewrite_panel_rules(&profile.routing_rules, balanced) {
                rules.push(GeodataSources::rewrite_rule(&r, &profile.geodata_sources));
            }
        }
    }

    if balanced {
        rules.push(json!({
            "type": "field",
            "network": "tcp,udp",
            "balancerTag": BALANCER_TAG
        }));
    }

    wrap_routing(rules, balanced, strategy)
}

fn wrap_routing(rules: Vec<Value>, balanced: bool, strategy: &str) -> Value {
    let mut routing = json!({
        "domainStrategy": "AsIs",
        "rules": rules
    });
    if balanced {
        let mut b = json!({
            "tag": BALANCER_TAG,
            "selector": [PROXY_TAG],
            "strategy": { "type": strategy }
        });
        if matches!(strategy, "leastping" | "leastload") {
            b.as_object_mut()
                .unwrap()
                .insert("fallbackTag".to_string(), json!(PROXY_TAG));
        }
        routing
            .as_object_mut()
            .unwrap()
            .insert("balancers".to_string(), json!([b]));
    }
    routing
}

fn set_target(rule: &mut Value, use_balancer: bool, outbound: Option<&str>) {
    if let Some(m) = rule.as_object_mut() {
        m.remove("outboundTag");
        m.remove("balancerTag");
        if use_balancer {
            m.insert("balancerTag".to_string(), json!(BALANCER_TAG));
        } else if let Some(tag) = outbound {
            m.insert("outboundTag".to_string(), json!(tag));
        }
    }
}

fn rewrite_panel_rules(raw: &str, balanced: bool) -> Vec<Value> {
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| {
            let mut m = v.as_object()?.clone();
            let target = m
                .remove("outboundTag")
                .or_else(|| m.remove("balancerTag"))
                .and_then(|t| t.as_str().map(|s| s.trim().to_ascii_lowercase()))
                .unwrap_or_default();
            match target.as_str() {
                "direct" | "freedom" | "bypass" => {
                    m.insert("outboundTag".to_string(), json!(DIRECT_TAG));
                }
                "block" | "blackhole" => {
                    m.insert("outboundTag".to_string(), json!(BLOCK_TAG));
                }
                _ if balanced => {
                    m.insert("balancerTag".to_string(), json!(BALANCER_TAG));
                }
                _ => {
                    m.insert("outboundTag".to_string(), json!(PROXY_TAG));
                }
            }
            Some(Value::Object(m))
        })
        .collect()
}

fn custom_route_rules(entries: &[String], outbound: &str, use_balancer: bool) -> Vec<Value> {
    let mut domains = Vec::new();
    let mut ips = Vec::new();
    for raw in entries {
        let e = raw.trim();
        if e.is_empty() {
            continue;
        }
        let lower = e.to_ascii_lowercase();
        if lower.starts_with("geoip:") {
            ips.push(format!("geoip:{}", &e[6..]));
        } else if lower.starts_with("geosite:") {
            domains.push(format!("geosite:{}", &e[8..]));
        } else if lower.starts_with("ext:") {
            let file = e[4..].split(':').next().unwrap_or("");
            if file.to_ascii_lowercase().contains("geoip") {
                ips.push(e.to_string());
            } else {
                domains.push(e.to_string());
            }
        } else if lower.starts_with("domain:")
            || lower.starts_with("full:")
            || lower.starts_with("regexp:")
            || lower.starts_with("keyword:")
            || lower.starts_with("dotless:")
        {
            domains.push(e.to_string());
        } else if is_ip_or_cidr(e) {
            ips.push(e.to_string());
        } else {
            domains.push(format!("domain:{e}"));
        }
    }
    let mut out = Vec::new();
    if !domains.is_empty() {
        let mut r = json!({ "type": "field", "domain": domains });
        set_target(&mut r, use_balancer, Some(outbound));
        out.push(r);
    }
    if !ips.is_empty() {
        let mut r = json!({ "type": "field", "ip": ips });
        set_target(&mut r, use_balancer, Some(outbound));
        out.push(r);
    }
    out
}

fn is_ip_or_cidr(entry: &str) -> bool {
    let ip_part = entry.split('/').next().unwrap_or(entry);
    ip_part.parse::<std::net::IpAddr>().is_ok()
}

fn sniffing_obj(enable_fakedns: bool) -> Value {
    let dest = if enable_fakedns {
        json!(["http", "tls", "quic", "fakedns"])
    } else {
        json!(["http", "tls", "quic"])
    };
    json!({
        "enabled": true,
        "destOverride": dest
    })
}

fn member_tag(index: usize) -> String {
    if index == 0 {
        PROXY_TAG.to_string()
    } else {
        format!("{PROXY_TAG}-{}", index + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_http_socks_and_windows_tun_with_wfp_and_dns() {
        let p = crate::parsers::links::parse_link(
            "vless://00000000-0000-0000-0000-000000000001@example.com:443?type=tcp&security=reality&sni=example.org&fp=chrome&pbk=PUBKEY&sid=abcd#DE",
        )
        .unwrap();
        let mut s = ConnectionSettings::default();
        s.tunnel_mode = TunnelMode::Tun;
        s.wfp_leak_preset = WfpLeakPreset::DnsAndMisconfig;
        s.tun_ipv6 = true;
        s.process_list = vec!["C:\\Apps\\Game.exe".to_string(), "chrome.exe".to_string()];

        let built = build_full(&p, &[], &s, 10809, 10808, 10085, false).unwrap();
        let v: Value = serde_json::from_str(&built.json).unwrap();
        let inbounds = v["inbounds"].as_array().unwrap();
        assert_eq!(inbounds.len(), 3);
        assert_eq!(inbounds[0]["protocol"], "http");
        assert_eq!(inbounds[1]["protocol"], "socks");
        assert_eq!(inbounds[2]["protocol"], "tun");
        assert_eq!(inbounds[2]["settings"]["autoSystemRoutingTable"], json!(["0.0.0.0/0", "::/0"]));
        assert_eq!(inbounds[2]["settings"]["autoOutboundsInterface"], "auto");
        assert_eq!(inbounds[2]["settings"]["autoSystemWfpBlockLeak"], json!(["dns", "misconfigtun"]));
        assert!(!inbounds[2]["settings"]["dns"].as_array().unwrap().is_empty());

        let rules = v["routing"]["rules"].as_array().unwrap();
        let proc_rule = rules.iter().find(|r| r.get("process").is_some()).unwrap();
        assert_eq!(proc_rule["process"], json!(["C:/Apps/Game.exe", "chrome"]));
    }

    #[test]
    fn omits_ipv6_route_when_disabled_in_registry() {
        let p = crate::parsers::links::parse_link("trojan://pw@example.com:443?sni=example.com#T").unwrap();
        let mut s = ConnectionSettings::default();
        s.tunnel_mode = TunnelMode::Tun;
        s.tun_ipv6 = true;
        let built = build_full(&p, &[], &s, 10809, 10808, 10085, true).unwrap();
        let v: Value = serde_json::from_str(&built.json).unwrap();
        assert_eq!(
            v["inbounds"][2]["settings"]["autoSystemRoutingTable"],
            json!(["0.0.0.0/0"])
        );
    }

    #[test]
    fn builds_hysteria2_finalmask_config() {
        let p = crate::parsers::links::parse_link(
            "hy2://pw@example.com:443/?sni=example.com&obfs=salamander&obfs-password=obfs&mport=20000-20010&upmbps=40&downmbps=80#H",
        )
        .unwrap();
        let ob = build_outbound(&p, PROXY_TAG).unwrap();
        assert_eq!(ob["protocol"], "hysteria");
        assert_eq!(ob["streamSettings"]["hysteriaSettings"]["version"], 2);
        assert_eq!(ob["streamSettings"]["finalmask"]["udp"][0]["type"], "salamander");
        assert_eq!(ob["streamSettings"]["finalmask"]["udp"][1]["type"], "udphop");
        assert_eq!(ob["streamSettings"]["finalmask"]["quicParams"]["brutalUp"], "40 mbps");
    }

    #[test]
    fn builds_fakedns_and_doh_dns_config() {
        let p = crate::parsers::links::parse_link("trojan://pw@example.com:443?sni=example.com#T").unwrap();
        let mut s = ConnectionSettings::default();
        s.tunnel_mode = TunnelMode::Tun;
        s.enable_fakedns = true;
        s.tun_dns = vec![
            "https://dns.quad9.net/dns-query".to_string(),
            "1.1.1.1".to_string(),
        ];
        let built = build_full(&p, &[], &s, 10809, 10808, 10085, false).unwrap();
        let v: Value = serde_json::from_str(&built.json).unwrap();
        assert_eq!(v["fakedns"][0]["ipPool"], "198.18.0.0/15");
        assert_eq!(v["dns"]["servers"][0], "fakedns");
        assert_eq!(v["dns"]["servers"][1], "https://dns.quad9.net/dns-query");
        // TUN settings.dns must contain IP addresses only (no raw DoH URL).
        assert_eq!(v["inbounds"][2]["settings"]["dns"], json!(["1.1.1.1"]));
        assert_eq!(
            v["inbounds"][2]["sniffing"]["destOverride"],
            json!(["http", "tls", "quic", "fakedns"])
        );
    }
}
