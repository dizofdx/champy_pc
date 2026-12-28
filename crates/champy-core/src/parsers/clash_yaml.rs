use crate::link_utils::{compute_link_key, strip_ipv6_brackets};
use crate::model::{Profile, ProfileType};
use serde_yaml_ng::{Mapping, Value};

pub fn parse(body: &str) -> Option<Vec<Profile>> {
    if !body.contains("proxies:") {
        return None;
    }
    let root: Value = serde_yaml_ng::from_str(body).ok()?;
    let proxies = root.get("proxies")?.as_sequence()?;
    let mut out = Vec::new();
    for item in proxies {
        if let Some(m) = item.as_mapping() {
            if let Some(mut p) = proxy_to_profile(m) {
                p.link_key = compute_link_key(&p);
                p.id = uuid::Uuid::new_v4().to_string();
                out.push(p);
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn proxy_to_profile(m: &Mapping) -> Option<Profile> {
    let kind = s(m, "type")?.to_ascii_lowercase();
    let ptype = match kind.as_str() {
        "vless" => ProfileType::Vless,
        "vmess" => ProfileType::Vmess,
        "trojan" => ProfileType::Trojan,
        "ss" | "shadowsocks" => ProfileType::Shadowsocks,
        "socks5" | "socks" => ProfileType::Socks,
        "http" => ProfileType::Http,
        "hysteria2" => ProfileType::Hysteria2,
        "wireguard" => ProfileType::Wireguard,
        _ => return None,
    };
    let server = strip_ipv6_brackets(&s(m, "server")?);
    let port = u(m, "port")?;
    let mut p = Profile {
        profile_type: ptype,
        remarks: s(m, "name").unwrap_or_else(|| format!("{server}:{port}")),
        server,
        server_port: port,
        network: if ptype == ProfileType::Hysteria2 {
            "hysteria".to_string()
        } else {
            s(m, "network").unwrap_or_else(|| "tcp".to_string()).to_ascii_lowercase()
        },
        sni: s(m, "servername").or_else(|| s(m, "sni")).unwrap_or_default(),
        fingerprint: s(m, "client-fingerprint").unwrap_or_default(),
        allow_insecure: b(m, "skip-cert-verify"),
        ..Profile::default()
    };

    if let Some(alpn) = m.get("alpn").and_then(Value::as_sequence) {
        p.alpn = alpn.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",");
    }
    if b(m, "tls") || ptype == ProfileType::Trojan || ptype == ProfileType::Hysteria2 {
        p.security = "tls".to_string();
    }
    if let Some(ro) = m.get("reality-opts").and_then(Value::as_mapping) {
        p.security = "reality".to_string();
        p.public_key = s(ro, "public-key").unwrap_or_default();
        p.short_id = s(ro, "short-id").unwrap_or_default();
    }

    match ptype {
        ProfileType::Vless => {
            p.password = s(m, "uuid")?;
            p.method = "none".to_string();
            p.flow = s(m, "flow").unwrap_or_default();
        }
        ProfileType::Vmess => {
            p.password = s(m, "uuid")?;
            p.method = s(m, "cipher").unwrap_or_else(|| "auto".to_string());
        }
        ProfileType::Trojan => {
            p.password = s(m, "password")?;
        }
        ProfileType::Shadowsocks => {
            p.method = s(m, "cipher")?;
            p.password = s(m, "password")?;
        }
        ProfileType::Socks | ProfileType::Http => {
            p.username = s(m, "username").unwrap_or_default();
            p.password = s(m, "password").unwrap_or_default();
        }
        ProfileType::Hysteria2 => {
            p.password = s(m, "password").unwrap_or_default();
            if s(m, "obfs").as_deref() == Some("salamander") {
                p.obfs_password = s(m, "obfs-password").unwrap_or_default();
            }
        }
        ProfileType::Wireguard => {
            p.wg_secret_key = s(m, "private-key")?;
            p.public_key = s(m, "public-key")?;
            p.wg_preshared_key = s(m, "pre-shared-key").unwrap_or_default();
            p.wg_local_address = s(m, "ip").unwrap_or_else(|| "10.0.0.2/32".to_string());
            p.wg_mtu = u(m, "mtu").unwrap_or(1420);
        }
        _ => {}
    }
    if let Some(ws) = m.get("ws-opts").and_then(Value::as_mapping) {
        p.path = s(ws, "path").unwrap_or_default();
        if let Some(hdr) = ws.get("headers").and_then(Value::as_mapping) {
            p.host = s(hdr, "Host").unwrap_or_default();
        }
    }
    if let Some(g) = m.get("grpc-opts").and_then(Value::as_mapping) {
        p.service_name = s(g, "grpc-service-name").unwrap_or_default();
    }
    Some(p)
}

fn s(m: &Mapping, k: &str) -> Option<String> {
    m.get(k).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn u(m: &Mapping, k: &str) -> Option<u16> {
    m.get(k).and_then(|v| match v {
        Value::Number(n) => n.as_u64().and_then(|x| u16::try_from(x).ok()),
        Value::String(s) => s.parse::<u16>().ok(),
        _ => None,
    })
}

fn b(m: &Mapping, k: &str) -> bool {
    m.get(k).and_then(Value::as_bool).unwrap_or(false)
}
