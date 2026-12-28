use crate::link_utils::{compute_link_key, strip_ipv6_brackets};
use crate::model::{Profile, ProfileType};
use serde_json::{Map, Value};

pub fn parse(body: &str) -> Option<Vec<Profile>> {
    let trimmed = body.trim().trim_start_matches('\u{FEFF}');
    if !trimmed.starts_with('{') {
        return None;
    }
    let root: Value = serde_json::from_str(trimmed).ok()?;
    let outbounds = root.get("outbounds")?.as_array()?;
    let mut out = Vec::new();
    for ob in outbounds {
        if let Some(m) = ob.as_object() {
            if let Some(mut p) = outbound_to_profile(m) {
                p.link_key = compute_link_key(&p);
                p.id = uuid::Uuid::new_v4().to_string();
                out.push(p);
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn outbound_to_profile(m: &Map<String, Value>) -> Option<Profile> {
    let kind = s(m, "type")?.to_ascii_lowercase();
    let ptype = match kind.as_str() {
        "vmess" => ProfileType::Vmess,
        "vless" => ProfileType::Vless,
        "hysteria2" => ProfileType::Hysteria2,
        "trojan" => ProfileType::Trojan,
        "shadowsocks" => ProfileType::Shadowsocks,
        "http" => ProfileType::Http,
        "socks" => ProfileType::Socks,
        _ => return None,
    };
    let server = strip_ipv6_brackets(&s(m, "server")?);
    let port = u(m, "server_port")?;
    let mut p = Profile {
        profile_type: ptype,
        remarks: s(m, "tag").unwrap_or_else(|| format!("{server}:{port}")),
        server,
        server_port: port,
        network: if ptype == ProfileType::Hysteria2 {
            "hysteria".to_string()
        } else {
            "tcp".to_string()
        },
        ..Profile::default()
    };

    match ptype {
        ProfileType::Vmess => {
            p.password = s(m, "uuid")?;
            p.method = s(m, "security").unwrap_or_else(|| "auto".to_string());
        }
        ProfileType::Vless => {
            p.password = s(m, "uuid")?;
            p.method = "none".to_string();
            p.flow = s(m, "flow").unwrap_or_default();
        }
        ProfileType::Trojan => {
            p.password = s(m, "password")?;
        }
        ProfileType::Shadowsocks => {
            p.method = s(m, "method")?;
            p.password = s(m, "password")?;
        }
        ProfileType::Socks | ProfileType::Http => {
            p.username = s(m, "username").unwrap_or_default();
            p.password = s(m, "password").unwrap_or_default();
        }
        ProfileType::Hysteria2 => {
            p.password = s(m, "password").unwrap_or_default();
            p.security = "tls".to_string();
            if let Some(obfs) = m.get("obfs").and_then(Value::as_object) {
                if s(obfs, "type").as_deref() == Some("salamander") {
                    p.obfs_password = s(obfs, "password").unwrap_or_default();
                }
            }
        }
        _ => {}
    }

    if let Some(tls) = m.get("tls").and_then(Value::as_object) {
        if tls.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            p.security = "tls".to_string();
            p.sni = s(tls, "server_name").unwrap_or_default();
            p.allow_insecure = tls.get("insecure").and_then(Value::as_bool).unwrap_or(false);
            if let Some(utls) = tls.get("utls").and_then(Value::as_object) {
                p.fingerprint = s(utls, "fingerprint").unwrap_or_default();
            }
            if let Some(real) = tls.get("reality").and_then(Value::as_object) {
                if real.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
                    p.security = "reality".to_string();
                    p.public_key = s(real, "public_key").unwrap_or_default();
                    p.short_id = s(real, "short_id").unwrap_or_default();
                }
            }
        }
    }

    if let Some(tr) = m.get("transport").and_then(Value::as_object) {
        if let Some(t) = s(tr, "type") {
            p.network = t.to_ascii_lowercase();
            p.path = s(tr, "path").unwrap_or_default();
            p.service_name = s(tr, "service_name").unwrap_or_default();
            if let Some(hdr) = tr.get("headers").and_then(Value::as_object) {
                p.host = s(hdr, "Host").unwrap_or_default();
            }
        }
    }
    Some(p)
}

fn s(m: &Map<String, Value>, k: &str) -> Option<String> {
    m.get(k).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn u(m: &Map<String, Value>, k: &str) -> Option<u16> {
    m.get(k).and_then(|v| v.as_u64().and_then(|x| u16::try_from(x).ok()))
}
