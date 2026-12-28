use crate::geodata::GeodataSources;
use crate::link_utils::{compute_link_key, strip_ipv6_brackets};
use crate::model::{Profile, ProfileType};
use serde_json::{Map, Value};
use std::collections::HashSet;

pub fn parse(body: &str) -> Option<Vec<Profile>> {
    let trimmed = body.trim().trim_start_matches('\u{FEFF}');
    if !(trimmed.starts_with('{')
        || trimmed.starts_with('[')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*"))
    {
        return None;
    }
    let clean = strip_json_comments(trimmed);
    let root: Value = serde_json::from_str(&clean).ok()?;
    let configs: Vec<&Value> = match &root {
        Value::Object(_) => vec![&root],
        Value::Array(arr) => arr.iter().filter(|v| v.is_object()).collect(),
        _ => return None,
    };

    let mut out = Vec::new();
    for cfg in configs {
        let remarks_base = cfg
            .get("remarks")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let geodata = GeodataSources::from_config(cfg);
        let rules_json = routing_rules_of(cfg);
        let outbounds = cfg
            .get("outbounds")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut tagged_profiles: Vec<(String, Profile)> = Vec::new();
        for ob in outbounds {
            for expanded in expand_endpoints(ob) {
                let tag = expanded
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(mut p) = outbound_to_profile(&expanded) {
                    p.remarks = if !remarks_base.is_empty() && !tag.is_empty() {
                        format!("{remarks_base} · {tag}")
                    } else if !remarks_base.is_empty() {
                        remarks_base.clone()
                    } else if !tag.is_empty() {
                        tag.clone()
                    } else {
                        format!("{}:{}", p.server, p.server_port)
                    };
                    p.routing_rules = rules_json.clone();
                    p.geodata_sources = geodata.clone();
                    p.link_key = compute_link_key(&p);
                    p.id = uuid::Uuid::new_v4().to_string();
                    tagged_profiles.push((tag, p));
                }
            }
        }

        let mut balancer_member_tags: HashSet<String> = HashSet::new();
        if let Some(balancers) = cfg
            .get("routing")
            .and_then(|r| r.get("balancers"))
            .and_then(Value::as_array)
        {
            for b in balancers {
                let b_tag = b.get("tag").and_then(Value::as_str).unwrap_or("balancer");
                let strategy = b
                    .get("strategy")
                    .and_then(|s| s.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("random")
                    .to_ascii_lowercase();
                let selectors: Vec<&str> = b
                    .get("selector")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let mut member_keys = Vec::new();
                for (t, p) in &tagged_profiles {
                    if selectors.iter().any(|sel| !sel.is_empty() && t.starts_with(sel)) {
                        balancer_member_tags.insert(t.clone());
                        member_keys.push(p.link_key.clone());
                    }
                }
                if !member_keys.is_empty() {
                    let mut bp = Profile {
                        id: uuid::Uuid::new_v4().to_string(),
                        profile_type: ProfileType::Balancer,
                        remarks: if remarks_base.is_empty() {
                            b_tag.to_string()
                        } else {
                            format!("{remarks_base} ({b_tag})")
                        },
                        balancer_strategy: normalize_strategy(&strategy),
                        balancer_member_keys: member_keys,
                        routing_rules: rules_json.clone(),
                        geodata_sources: geodata.clone(),
                        ..Profile::default()
                    };
                    bp.link_key = compute_link_key(&bp);
                    out.push(bp);
                }
            }
        }

        for (tag, mut p) in tagged_profiles {
            if balancer_member_tags.contains(&tag) {
                p.hidden = true;
            }
            out.push(p);
        }
    }

    if out.is_empty() { None } else { Some(out) }
}

fn normalize_strategy(s: &str) -> String {
    match s {
        "leastping" | "leastload" | "roundrobin" | "random" => s.to_string(),
        _ => "random".to_string(),
    }
}

fn expand_endpoints(ob: &Value) -> Vec<Value> {
    let Some(map) = ob.as_object() else {
        return Vec::new();
    };
    let proto = map.get("protocol").and_then(Value::as_str).unwrap_or("");
    let array_key = match proto {
        "vless" | "vmess" => Some("vnext"),
        "trojan" | "shadowsocks" | "socks" | "http" => Some("servers"),
        _ => None,
    };
    let Some(key) = array_key else {
        return vec![ob.clone()];
    };
    let Some(items) = map
        .get("settings")
        .and_then(|s| s.get(key))
        .and_then(Value::as_array)
    else {
        return vec![ob.clone()];
    };
    items
        .iter()
        .map(|entry| {
            let mut cloned = map.clone();
            let mut settings = Map::new();
            if let Some(em) = entry.as_object() {
                for (k, v) in em {
                    if k == "users" {
                        if let Some(user) = v.as_array().and_then(|a| a.first()).and_then(Value::as_object) {
                            for (uk, uv) in user {
                                settings.entry(uk.clone()).or_insert_with(|| uv.clone());
                            }
                        }
                    } else {
                        settings.insert(k.clone(), v.clone());
                    }
                }
            }
            cloned.insert("settings".to_string(), Value::Object(settings));
            Value::Object(cloned)
        })
        .collect()
}

fn outbound_to_profile(ob: &Value) -> Option<Profile> {
    let proto = ob.get("protocol").and_then(Value::as_str)?.to_ascii_lowercase();
    let ptype = match proto.as_str() {
        "vless" => ProfileType::Vless,
        "vmess" => ProfileType::Vmess,
        "trojan" => ProfileType::Trojan,
        "shadowsocks" => ProfileType::Shadowsocks,
        "socks" => ProfileType::Socks,
        "http" => ProfileType::Http,
        "hysteria" => ProfileType::Hysteria2,
        "wireguard" => ProfileType::Wireguard,
        _ => return None,
    };
    let settings = ob.get("settings")?.as_object()?;
    let mut p = Profile {
        profile_type: ptype,
        ..Profile::default()
    };

    if ptype == ProfileType::Wireguard {
        p.wg_secret_key = str_of(settings, "secretKey")?;
        p.wg_local_address = settings
            .get("address")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","))
            .unwrap_or_default();
        p.wg_mtu = settings.get("mtu").and_then(Value::as_u64).unwrap_or(1420) as u16;
        if let Some(res) = settings.get("reserved").and_then(Value::as_array) {
            p.wg_reserved = res
                .iter()
                .filter_map(Value::as_u64)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",");
        }
        let peer = settings.get("peers").and_then(Value::as_array)?.first()?.as_object()?;
        p.public_key = str_of(peer, "publicKey")?;
        p.wg_preshared_key = str_of(peer, "preSharedKey").unwrap_or_default();
        let ep = str_of(peer, "endpoint")?;
        let (h, port) = if let Some(rest) = ep.strip_prefix('[') {
            let (a, b) = rest.split_once("]:")?;
            (a.to_string(), b.parse::<u16>().ok()?)
        } else {
            let (a, b) = ep.rsplit_once(':')?;
            (a.to_string(), b.parse::<u16>().ok()?)
        };
        p.server = h;
        p.server_port = port;
        return Some(p);
    }

    p.server = strip_ipv6_brackets(&str_of(settings, "address")?);
    p.server_port = num_u16(settings, "port")?;

    match ptype {
        ProfileType::Vless => {
            p.password = str_of(settings, "id")?;
            p.method = str_of(settings, "encryption").unwrap_or_else(|| "none".to_string());
            p.flow = str_of(settings, "flow").unwrap_or_default();
        }
        ProfileType::Vmess => {
            p.password = str_of(settings, "id")?;
            p.method = str_of(settings, "security").unwrap_or_else(|| "auto".to_string());
        }
        ProfileType::Trojan => {
            p.password = str_of(settings, "password")?;
            p.flow = str_of(settings, "flow").unwrap_or_default();
        }
        ProfileType::Shadowsocks => {
            p.method = str_of(settings, "method")?;
            p.password = str_of(settings, "password")?;
        }
        ProfileType::Socks | ProfileType::Http => {
            p.username = str_of(settings, "user").unwrap_or_default();
            p.password = str_of(settings, "pass").unwrap_or_default();
            if ptype == ProfileType::Http && p.username.is_empty() && !p.password.is_empty() {
                return None;
            }
        }
        ProfileType::Hysteria2 => {
            p.network = "hysteria".to_string();
        }
        _ => {}
    }

    if let Some(stream) = ob.get("streamSettings").and_then(Value::as_object) {
        apply_stream_settings(&mut p, stream);
    }
    Some(p)
}

fn apply_stream_settings(p: &mut Profile, stream: &Map<String, Value>) {
    if let Some(net) = str_of(stream, "network") {
        p.network = net.to_ascii_lowercase();
    } else if p.network.is_empty() {
        p.network = "tcp".to_string();
    }
    if let Some(sec) = str_of(stream, "security") {
        p.security = sec.to_ascii_lowercase();
    }
    if let Some(tls) = stream.get("tlsSettings").and_then(Value::as_object) {
        if p.security.is_empty() {
            p.security = "tls".to_string();
        }
        p.sni = str_of(tls, "serverName").unwrap_or_default();
        p.fingerprint = str_of(tls, "fingerprint").unwrap_or_default();
        p.allow_insecure = tls.get("allowInsecure").and_then(Value::as_bool).unwrap_or(false);
        if let Some(alpn) = tls.get("alpn").and_then(Value::as_array) {
            p.alpn = alpn.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(",");
        }
    }
    if let Some(real) = stream.get("realitySettings").and_then(Value::as_object) {
        if p.security.is_empty() {
            p.security = "reality".to_string();
        }
        p.sni = str_of(real, "serverName").unwrap_or_default();
        p.fingerprint = str_of(real, "fingerprint").unwrap_or_default();
        p.public_key = str_of(real, "publicKey").unwrap_or_default();
        p.short_id = str_of(real, "shortId").unwrap_or_default();
        p.spider_x = str_of(real, "spiderX").unwrap_or_default();
    }
    match p.network.as_str() {
        "ws" | "websocket" => {
            if let Some(ws) = stream.get("wsSettings").and_then(Value::as_object) {
                p.path = str_of(ws, "path").unwrap_or_default();
                p.host = str_of(ws, "host")
                    .or_else(|| {
                        ws.get("headers")
                            .and_then(|h| h.get("Host"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .unwrap_or_default();
            }
        }
        "httpupgrade" => {
            if let Some(up) = stream.get("httpupgradeSettings").and_then(Value::as_object) {
                p.path = str_of(up, "path").unwrap_or_default();
                p.host = str_of(up, "host").unwrap_or_default();
            }
        }
        "grpc" => {
            if let Some(g) = stream.get("grpcSettings").and_then(Value::as_object) {
                p.service_name = str_of(g, "serviceName").unwrap_or_default();
                p.authority = str_of(g, "authority").unwrap_or_default();
                if g.get("multiMode").and_then(Value::as_bool).unwrap_or(false) {
                    p.mode = "multi".to_string();
                }
            }
        }
        "xhttp" | "splithttp" => {
            if let Some(x) = stream.get("xhttpSettings").and_then(Value::as_object) {
                p.path = str_of(x, "path").unwrap_or_default();
                p.host = str_of(x, "host").unwrap_or_default();
                p.mode = str_of(x, "mode").unwrap_or_else(|| "auto".to_string());
                if let Some(extra) = x.get("extra") {
                    p.xhttp_extra = Some(extra.to_string());
                }
            }
        }
        "kcp" | "mkcp" => {
            if let Some(k) = stream.get("kcpSettings").and_then(Value::as_object) {
                p.header_type = k
                    .get("header")
                    .and_then(|h| h.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("none")
                    .to_string();
                p.seed = str_of(k, "seed").unwrap_or_default();
            }
        }
        "tcp" | "raw" => {
            let tcp = stream
                .get("tcpSettings")
                .or_else(|| stream.get("rawSettings"))
                .and_then(Value::as_object);
            if let Some(t) = tcp {
                if let Some(hdr) = t.get("header").and_then(Value::as_object) {
                    if str_of(hdr, "type").as_deref() == Some("http") {
                        p.header_type = "http".to_string();
                        if let Some(req) = hdr.get("request").and_then(Value::as_object) {
                            if let Some(host_arr) = req
                                .get("headers")
                                .and_then(|h| h.get("Host"))
                                .and_then(Value::as_array)
                            {
                                p.host = host_arr
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(",");
                            }
                            if let Some(path_arr) = req.get("path").and_then(Value::as_array) {
                                p.path = path_arr
                                    .first()
                                    .and_then(Value::as_str)
                                    .unwrap_or("/")
                                    .to_string();
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    if p.profile_type == ProfileType::Hysteria2 || p.network == "hysteria" {
        if let Some(hs) = stream.get("hysteriaSettings").and_then(Value::as_object) {
            if let Some(auth) = str_of(hs, "auth") {
                p.password = auth;
            }
        }
        if let Some(fm) = stream.get("finalmask").and_then(Value::as_object) {
            if let Some(udp) = fm.get("udp").and_then(Value::as_array) {
                for m in udp {
                    let kind = m.get("type").and_then(Value::as_str).unwrap_or("");
                    let ms = m.get("settings").and_then(Value::as_object);
                    if kind == "salamander" {
                        if let Some(pw) = ms.and_then(|s| str_of(s, "password")) {
                            p.obfs_password = pw;
                        }
                    } else if kind == "udphop" {
                        if let Some(rp) = ms.and_then(|s| str_of(s, "remotePorts")) {
                            p.port_hopping = rp;
                        }
                        if let Some(iv) = ms.and_then(|s| s.get("interval")) {
                            p.port_hopping_interval = match iv {
                                Value::String(s) => s.clone(),
                                Value::Number(n) => n.to_string(),
                                _ => String::new(),
                            };
                        }
                    }
                }
            }
        }
    }
}

fn routing_rules_of(cfg: &Value) -> String {
    let Some(rules) = cfg
        .get("routing")
        .and_then(|r| r.get("rules"))
        .and_then(Value::as_array)
    else {
        return String::new();
    };
    let out_protos: std::collections::HashMap<String, String> = cfg
        .get("outbounds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|o| {
                    let tag = o.get("tag")?.as_str()?;
                    let proto = o.get("protocol")?.as_str()?;
                    Some((tag.to_string(), proto.to_ascii_lowercase()))
                })
                .collect()
        })
        .unwrap_or_default();

    let kept: Vec<Value> = rules
        .iter()
        .filter(|r| r.is_object())
        .map(|r| {
            let mut m = r.as_object().cloned().unwrap_or_default();
            if let Some(tag) = m.get("outboundTag").and_then(Value::as_str).map(str::to_string) {
                let normalized = match out_protos.get(&tag).map(String::as_str) {
                    Some("freedom") => "direct",
                    Some("blackhole") => "block",
                    _ => "proxy",
                };
                m.insert("outboundTag".to_string(), Value::String(normalized.to_string()));
            }
            Value::Object(m)
        })
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        serde_json::to_string(&kept).unwrap_or_default()
    }
}

fn strip_json_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn str_of(m: &Map<String, Value>, k: &str) -> Option<String> {
    m.get(k).and_then(|v| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn num_u16(m: &Map<String, Value>, k: &str) -> Option<u16> {
    m.get(k).and_then(|v| match v {
        Value::Number(n) => n.as_u64().and_then(|x| u16::try_from(x).ok()),
        Value::String(s) => s.parse::<u16>().ok(),
        _ => None,
    })
}
