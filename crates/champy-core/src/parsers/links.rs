use crate::link_utils::{compute_link_key, decode_base64_utf8, decode_uri_component, strip_ipv6_brackets};
use crate::model::{Profile, ProfileType};
use serde_json::Value;
use std::collections::HashMap;
use url::Url;

pub fn parse_link(raw: &str) -> Option<Profile> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut profile = if lower.starts_with("vmess://") {
        parse_vmess(trimmed)
    } else if lower.starts_with("vless://") {
        parse_vless(trimmed)
    } else if lower.starts_with("trojan://") {
        parse_trojan(trimmed)
    } else if lower.starts_with("ss://") {
        parse_shadowsocks(trimmed)
    } else if lower.starts_with("socks://") || lower.starts_with("socks5://") {
        parse_socks(trimmed)
    } else if lower.starts_with("hy2://") || lower.starts_with("hysteria2://") {
        parse_hysteria2(trimmed)
    } else if lower.starts_with("wireguard://") || lower.starts_with("wg://") {
        parse_wireguard_uri(trimmed)
    } else {
        None
    }?;
    if !validate_profile(&profile) {
        return None;
    }
    if profile.link_key.is_empty() {
        profile.link_key = compute_link_key(&profile);
    }
    if profile.id.is_empty() {
        profile.id = uuid::Uuid::new_v4().to_string();
    }
    Some(profile)
}

pub fn parse_http_proxy(line: &str) -> Option<Profile> {
    let trimmed = line.trim();
    let lower = trimmed.to_ascii_lowercase();
    let is_https = lower.starts_with("https://");
    if !is_https && !lower.starts_with("http://") {
        return None;
    }
    let u = Url::parse(trimmed).ok()?;
    let host = strip_ipv6_brackets(u.host_str()?);
    let port = u.port().unwrap_or(if is_https { 443 } else { 80 });
    let username = decode_uri_component(u.username());
    let password = u.password().map(decode_uri_component).unwrap_or_default();
    if username.is_empty() && !password.is_empty() {
        return None;
    }
    let remarks = u.fragment().map(decode_uri_component).unwrap_or_else(|| format!("{host}:{port}"));
    let mut p = draft(ProfileType::Http);
    p.remarks = remarks;
    p.server = host;
    p.server_port = port;
    p.username = username;
    p.password = password;
    p.security = if is_https { "tls".to_string() } else { String::new() };
    p.link_key = compute_link_key(&p);
    p.id = uuid::Uuid::new_v4().to_string();
    Some(p)
}

pub fn parse_wireguard_conf(text: &str) -> Option<Profile> {
    let mut section = "";
    let mut private_key = String::new();
    let mut address = String::new();
    let mut mtu: u16 = 1420;
    let mut public_key = String::new();
    let mut preshared_key = String::new();
    let mut endpoint = String::new();
    let mut got_peer = false;

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.eq_ignore_ascii_case("[Interface]") {
            section = "interface";
            continue;
        }
        if line.eq_ignore_ascii_case("[Peer]") {
            if got_peer {
                break;
            }
            got_peer = true;
            section = "peer";
            continue;
        }
        if line.starts_with('[') {
            section = "";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match (section, key.as_str()) {
            ("interface", "privatekey") => private_key = val.to_string(),
            ("interface", "address") => address = val.to_string(),
            ("interface", "mtu") => {
                if let Ok(m) = val.parse::<u16>() {
                    mtu = m;
                }
            }
            ("peer", "publickey") => public_key = val.to_string(),
            ("peer", "presharedkey") => preshared_key = val.to_string(),
            ("peer", "endpoint") => endpoint = val.to_string(),
            _ => {}
        }
    }

    if private_key.is_empty() || public_key.is_empty() || endpoint.is_empty() {
        return None;
    }
    let (host, port) = split_host_port(&endpoint)?;
    let mut p = draft(ProfileType::Wireguard);
    p.remarks = format!("WG {host}:{port}");
    p.server = host;
    p.server_port = port;
    p.wg_secret_key = private_key;
    p.wg_local_address = address;
    p.wg_mtu = mtu;
    p.public_key = public_key;
    p.wg_preshared_key = preshared_key;
    p.link_key = compute_link_key(&p);
    p.id = uuid::Uuid::new_v4().to_string();
    Some(p)
}

fn draft(profile_type: ProfileType) -> Profile {
    Profile {
        profile_type,
        network: if profile_type == ProfileType::Hysteria2 {
            "hysteria".to_string()
        } else {
            "tcp".to_string()
        },
        ..Profile::default()
    }
}

fn validate_profile(p: &Profile) -> bool {
    if p.server.trim().is_empty() || p.server_port == 0 {
        return false;
    }
    match p.profile_type {
        ProfileType::Vmess | ProfileType::Vless | ProfileType::Trojan => !p.password.trim().is_empty(),
        ProfileType::Shadowsocks => !p.method.trim().is_empty() && !p.password.is_empty(),
        ProfileType::Wireguard => !p.wg_secret_key.trim().is_empty() && !p.public_key.trim().is_empty(),
        ProfileType::Socks | ProfileType::Http | ProfileType::Hysteria2 => true,
        ProfileType::Balancer | ProfileType::Naive => false,
    }
}

fn parse_vmess(s: &str) -> Option<Profile> {
    let body = &s[8..];
    if body.split('#').next().unwrap_or("").contains('@') {
        return parse_vmess_uri(s);
    }
    let decoded = decode_base64_utf8(body)?;
    let v: Value = serde_json::from_str(&decoded).ok()?;
    let field = |name: &str| -> String {
        match v.get(name) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    };
    let port = field("port").parse::<u16>().ok()?;
    let mut p = draft(ProfileType::Vmess);
    p.remarks = {
        let ps = field("ps");
        if ps.is_empty() { format!("{}:{port}", field("add")) } else { ps }
    };
    p.server = strip_ipv6_brackets(&field("add"));
    p.server_port = port;
    p.password = field("id");
    p.method = {
        let sc = field("scy");
        if sc.is_empty() { "auto".to_string() } else { sc }
    };
    let net = field("net").to_ascii_lowercase();
    p.network = if net.is_empty() { "tcp".to_string() } else { net };
    p.header_type = field("type");
    p.host = field("host");
    p.path = field("path");
    if p.network == "grpc" {
        p.service_name = p.path.clone();
        p.authority = p.host.clone();
    } else if p.network == "kcp" || p.network == "mkcp" {
        p.seed = p.path.clone();
    }
    let tls = field("tls").to_ascii_lowercase();
    if tls == "tls" {
        p.security = "tls".to_string();
    }
    p.sni = field("sni");
    p.fingerprint = field("fp");
    p.alpn = field("alpn");
    Some(p)
}

fn parse_vmess_uri(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let mut p = draft(ProfileType::Vmess);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(443);
    p.password = decode_uri_component(u.username());
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    let q = query_map(&u);
    p.method = q.get("encryption").cloned().unwrap_or_else(|| "auto".to_string());
    apply_query_params(&mut p, &q);
    Some(p)
}

fn parse_vless(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let mut p = draft(ProfileType::Vless);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(443);
    p.password = decode_uri_component(u.username());
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    let q = query_map(&u);
    p.method = q.get("encryption").cloned().unwrap_or_else(|| "none".to_string());
    p.flow = q.get("flow").cloned().unwrap_or_default();
    apply_query_params(&mut p, &q);
    Some(p)
}

fn parse_trojan(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let mut p = draft(ProfileType::Trojan);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(443);
    p.password = decode_uri_component(u.username());
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    p.security = "tls".to_string();
    let q = query_map(&u);
    p.flow = q.get("flow").cloned().unwrap_or_default();
    apply_query_params(&mut p, &q);
    Some(p)
}

fn parse_shadowsocks(s: &str) -> Option<Profile> {
    if s[5..].split('#').next().unwrap_or("").contains('@') {
        parse_ss_sip002(s)
    } else {
        parse_ss_legacy(s)
    }
}

fn parse_ss_sip002(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let host = strip_ipv6_brackets(u.host_str()?);
    let port = u.port()?;
    let (method, password) = if let Some(pw) = u.password() {
        (decode_uri_component(u.username()), decode_uri_component(pw))
    } else {
        let decoded = decode_base64_utf8(&decode_uri_component(u.username()))?;
        let (m, pw) = decoded.split_once(':')?;
        (m.to_string(), pw.to_string())
    };
    let mut p = draft(ProfileType::Shadowsocks);
    p.server = host;
    p.server_port = port;
    p.method = method;
    p.password = password;
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    let q = query_map(&u);
    if let Some(plugin) = q.get("plugin") {
        let pairs: HashMap<String, String> = plugin
            .split(';')
            .filter_map(|part| part.split_once('='))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        if pairs.get("obfs").map(String::as_str) == Some("http") {
            p.network = "tcp".to_string();
            p.header_type = "http".to_string();
            p.host = pairs.get("obfs-host").cloned().unwrap_or_default();
        }
    }
    Some(p)
}

fn parse_ss_legacy(s: &str) -> Option<Profile> {
    let rest = &s[5..];
    let (b64, frag) = match rest.split_once('#') {
        Some((a, b)) => (a, decode_uri_component(b)),
        None => (rest, String::new()),
    };
    let decoded = decode_base64_utf8(b64)?;
    let (cred, endpoint) = decoded.rsplit_once('@')?;
    let (method, password) = cred.split_once(':')?;
    let (host, port) = split_host_port(endpoint)?;
    let mut p = draft(ProfileType::Shadowsocks);
    p.server = host;
    p.server_port = port;
    p.method = method.to_string();
    p.password = password.to_string();
    p.remarks = if frag.is_empty() { format!("{}:{port}", p.server) } else { frag };
    Some(p)
}

fn parse_socks(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let mut p = draft(ProfileType::Socks);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(1080);
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    if !u.username().is_empty() {
        if let Some(pw) = u.password() {
            p.username = decode_uri_component(u.username());
            p.password = decode_uri_component(pw);
        } else if let Some(decoded) = decode_base64_utf8(&decode_uri_component(u.username())) {
            if let Some((usr, pw)) = decoded.split_once(':') {
                if !usr.is_empty() {
                    p.username = usr.to_string();
                    p.password = pw.to_string();
                }
            }
        }
    }
    Some(p)
}

fn parse_hysteria2(s: &str) -> Option<Profile> {
    let normalized = if s.len() >= 6 && s[..6].eq_ignore_ascii_case("hy2://") {
        format!("hysteria2://{}", &s[6..])
    } else {
        s.to_string()
    };
    let u = Url::parse(&normalized).ok()?;
    let mut p = draft(ProfileType::Hysteria2);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(443);
    p.password = if let Some(pw) = u.password() {
        format!("{}:{}", decode_uri_component(u.username()), decode_uri_component(pw))
    } else {
        decode_uri_component(u.username())
    };
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    p.network = "hysteria".to_string();
    p.security = "tls".to_string();
    let q = query_map(&u);
    p.sni = q.get("sni").cloned().unwrap_or_default();
    p.allow_insecure = q.get("insecure").is_some_and(|v| is_truthy(v));
    p.fingerprint = q.get("fp").cloned().unwrap_or_default();
    p.alpn = q.get("alpn").cloned().unwrap_or_default();
    if q.get("obfs").map(|s| s.to_ascii_lowercase()).as_deref() == Some("salamander") {
        p.obfs_password = q.get("obfs-password").cloned().unwrap_or_default();
    }
    if let Some(mport) = q.get("mport").filter(|s| !s.trim().is_empty()) {
        p.port_hopping = mport.clone();
    }
    if let Some(iv) = q.get("mport-interval").or_else(|| q.get("hop-interval")) {
        p.port_hopping_interval = iv.clone();
    }
    if let Some(up) = q.get("upmbps").and_then(|v| v.parse::<u32>().ok()) {
        p.hysteria_up_mbps = Some(up);
    }
    if let Some(down) = q.get("downmbps").and_then(|v| v.parse::<u32>().ok()) {
        p.hysteria_down_mbps = Some(down);
    }
    Some(p)
}

fn parse_wireguard_uri(s: &str) -> Option<Profile> {
    let u = Url::parse(s).ok()?;
    let q = query_map(&u);
    let mut p = draft(ProfileType::Wireguard);
    p.server = strip_ipv6_brackets(u.host_str()?);
    p.server_port = u.port().unwrap_or(51820);
    p.wg_secret_key = decode_uri_component(u.username());
    p.remarks = fragment_or_endpoint(&u, &p.server, p.server_port);
    p.public_key = q.get("publickey").cloned().unwrap_or_default();
    p.wg_preshared_key = q.get("presharedkey").cloned().unwrap_or_default();
    p.wg_local_address = q.get("address").cloned().unwrap_or_else(|| "10.0.0.2/32".to_string());
    p.wg_mtu = q.get("mtu").and_then(|m| m.parse::<u16>().ok()).unwrap_or(1420);
    p.wg_reserved = q.get("reserved").cloned().unwrap_or_default();
    Some(p)
}

fn apply_query_params(p: &mut Profile, q: &HashMap<String, String>) {
    if let Some(t) = q.get("type").or_else(|| q.get("net")) {
        let lower = t.to_ascii_lowercase();
        p.network = if lower.is_empty() { "tcp".to_string() } else { lower };
    }
    if let Some(sec) = q.get("security") {
        p.security = sec.to_ascii_lowercase();
    }
    if let Some(h) = q.get("headertype") {
        p.header_type = h.clone();
    }
    if let Some(host) = q.get("host") {
        p.host = host.clone();
    }
    if let Some(path) = q.get("path") {
        p.path = path.clone();
    }
    if let Some(sn) = q.get("servicename") {
        p.service_name = sn.clone();
    }
    if let Some(auth) = q.get("authority") {
        p.authority = auth.clone();
    }
    if let Some(mode) = q.get("mode") {
        p.mode = mode.clone();
    }
    if let Some(seed) = q.get("seed") {
        p.seed = seed.clone();
    }
    if let Some(extra) = q.get("extra").filter(|s| !s.is_empty()) {
        p.xhttp_extra = Some(extra.clone());
    }
    if let Some(sni) = q.get("sni").or_else(|| q.get("peer")) {
        p.sni = sni.clone();
    }
    if let Some(fp) = q.get("fp") {
        p.fingerprint = fp.clone();
    }
    if let Some(alpn) = q.get("alpn") {
        p.alpn = alpn.clone();
    }
    if let Some(ins) = q.get("allowinsecure").or_else(|| q.get("insecure")) {
        p.allow_insecure = is_truthy(ins);
    }
    if let Some(pbk) = q.get("pbk") {
        p.public_key = pbk.clone();
    }
    if let Some(sid) = q.get("sid") {
        p.short_id = sid.clone();
    }
    if let Some(spx) = q.get("spx") {
        p.spider_x = spx.clone();
    }
}

fn query_map(u: &Url) -> HashMap<String, String> {
    u.query_pairs()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.into_owned()))
        .collect()
}

fn fragment_or_endpoint(u: &Url, host: &str, port: u16) -> String {
    u.fragment()
        .map(decode_uri_component)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{host}:{port}"))
}

fn split_host_port(endpoint: &str) -> Option<(String, u16)> {
    let e = endpoint.trim();
    if let Some(rest) = e.strip_prefix('[') {
        let (h, p) = rest.split_once("]:")?;
        return Some((h.to_string(), p.parse::<u16>().ok()?));
    }
    let (h, p) = e.rsplit_once(':')?;
    Some((h.to_string(), p.parse::<u16>().ok()?))
}

fn is_truthy(s: &str) -> bool {
    s == "1" || s.eq_ignore_ascii_case("true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vless_reality_link() {
        let link = "vless://00000000-0000-0000-0000-000000000001@example.com:443?type=tcp&security=reality&sni=example.org&fp=chrome&pbk=PUBKEY&sid=abcd&flow=xtls-rprx-vision#%F0%9F%87%A9%F0%9F%87%AA%20Test";
        let p = parse_link(link).unwrap();
        assert_eq!(p.profile_type, ProfileType::Vless);
        assert_eq!(p.server, "example.com");
        assert_eq!(p.server_port, 443);
        assert_eq!(p.security, "reality");
        assert_eq!(p.sni, "example.org");
        assert_eq!(p.flow, "xtls-rprx-vision");
        assert_eq!(p.public_key, "PUBKEY");
        assert_eq!(p.short_id, "abcd");
        assert_eq!(p.remarks, "🇩🇪 Test");
    }

    #[test]
    fn parses_hysteria2_with_salamander_and_hopping() {
        let link = "hy2://pass123@example.com:443/?sni=example.com&obfs=salamander&obfs-password=obfspw&mport=20000-30000&upmbps=50&downmbps=100#Hy2";
        let p = parse_link(link).unwrap();
        assert_eq!(p.profile_type, ProfileType::Hysteria2);
        assert_eq!(p.network, "hysteria");
        assert_eq!(p.obfs_password, "obfspw");
        assert_eq!(p.port_hopping, "20000-30000");
        assert_eq!(p.hysteria_up_mbps, Some(50));
        assert_eq!(p.hysteria_down_mbps, Some(100));
    }

    #[test]
    fn parses_ss_sip002_and_wireguard_conf() {
        let ss = "ss://YWVzLTI1Ni1nY206c2VjcmV0@example.com:8388#SS";
        let p = parse_link(ss).unwrap();
        assert_eq!(p.profile_type, ProfileType::Shadowsocks);
        assert_eq!(p.method, "aes-256-gcm");
        assert_eq!(p.password, "secret");

        let wg = "[Interface]\nPrivateKey = PRIV\nAddress = 10.0.0.2/32\nMTU = 1380\n[Peer]\nPublicKey = PUB\nEndpoint = 1.2.3.4:51820\n";
        let pw = parse_wireguard_conf(wg).unwrap();
        assert_eq!(pw.profile_type, ProfileType::Wireguard);
        assert_eq!(pw.server, "1.2.3.4");
        assert_eq!(pw.server_port, 51820);
        assert_eq!(pw.wg_mtu, 1380);
    }
}
