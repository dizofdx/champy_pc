use crate::model::{Profile, ProfileType};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};

pub fn decode_base64_utf8(input: &str) -> Option<String> {
    let bytes = decode_base64_bytes(input)?;
    String::from_utf8(bytes).ok()
}

pub fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return None;
    }
    let trimmed = cleaned.trim_end_matches('=');
    for engine in [
        &STANDARD_NO_PAD,
        &URL_SAFE_NO_PAD,
        &STANDARD,
        &URL_SAFE,
    ] {
        if let Ok(b) = engine.decode(trimmed) {
            return Some(b);
        }
        if let Ok(b) = engine.decode(&cleaned) {
            return Some(b);
        }
    }
    None
}

pub fn decode_uri_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn ipv6_brackets(host: &str) -> String {
    let h = host.trim();
    if h.contains(':') && !h.starts_with('[') && !h.ends_with(']') {
        format!("[{h}]")
    } else {
        h.to_string()
    }
}

pub fn strip_ipv6_brackets(host: &str) -> String {
    let h = host.trim();
    if h.starts_with('[') && h.ends_with(']') && h.len() >= 2 {
        h[1..h.len() - 1].to_string()
    } else {
        h.to_string()
    }
}

pub fn compute_link_key(p: &Profile) -> String {
    let mut hasher = Sha256::new();
    for part in [
        p.profile_type.label(),
        p.server.trim().to_ascii_lowercase().as_str(),
        &p.server_port.to_string(),
        p.password.as_str(),
        p.username.as_str(),
        p.method.as_str(),
        p.flow.as_str(),
        p.network.as_str(),
        p.header_type.as_str(),
        p.host.as_str(),
        p.path.as_str(),
        p.service_name.as_str(),
        p.security.as_str(),
        p.sni.as_str(),
        p.public_key.as_str(),
        p.short_id.as_str(),
        p.obfs_password.as_str(),
        p.port_hopping.as_str(),
        p.wg_secret_key.as_str(),
        p.wg_local_address.as_str(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0x1f]);
    }
    if p.profile_type == ProfileType::Balancer {
        hasher.update(p.balancer_strategy.as_bytes());
        hasher.update([0x1f]);
        for k in &p.balancer_member_keys {
            hasher.update(k.as_bytes());
            hasher.update([0x1e]);
        }
    }
    hex::encode(hasher.finalize())
}

/// Extracts an ISO-3166 alpha-2 country code from regional indicator flag emoji or common tags
/// in a profile remark so native Rust UI can paint crisp geometric/badge flags without emoji tofu.
pub fn extract_country_code(remarks: &str) -> Option<String> {
    let mut chars = remarks.chars().peekable();
    while let Some(ch) = chars.next() {
        let code = ch as u32;
        if (0x1F1E6..=0x1F1FF).contains(&code) {
            if let Some(&next_ch) = chars.peek() {
                let next_code = next_ch as u32;
                if (0x1F1E6..=0x1F1FF).contains(&next_code) {
                    chars.next();
                    let a = (b'A' + (code - 0x1F1E6) as u8) as char;
                    let b = (b'A' + (next_code - 0x1F1E6) as u8) as char;
                    return Some(format!("{a}{b}"));
                }
            }
        }
    }
    let upper = remarks.to_uppercase();
    for (kw, cc) in [
        ("NETHERLANDS", "NL"),
        ("HOLLAND", "NL"),
        ("GERMANY", "DE"),
        ("DEUTSCHLAND", "DE"),
        ("FRANKFURT", "DE"),
        ("FINLAND", "FI"),
        ("HELSINKI", "FI"),
        ("SWEDEN", "SE"),
        ("STOCKHOLM", "SE"),
        ("UNITED KINGDOM", "GB"),
        ("ENGLAND", "GB"),
        ("LONDON", "GB"),
        ("FRANCE", "FR"),
        ("PARIS", "FR"),
        ("POLAND", "PL"),
        ("WARSAW", "PL"),
        ("TURKEY", "TR"),
        ("ISTANBUL", "TR"),
        ("SWITZERLAND", "CH"),
        ("ZURICH", "CH"),
        ("AUSTRIA", "AT"),
        ("VIENNA", "AT"),
        ("ITALY", "IT"),
        ("MILAN", "IT"),
        ("SPAIN", "ES"),
        ("MADRID", "ES"),
        ("BARCELONA", "ES"),
        ("ESTONIA", "EE"),
        ("LATVIA", "LV"),
        ("LITHUANIA", "LT"),
        ("RUSSIA", "RU"),
        ("MOSCOW", "RU"),
        ("UNITED STATES", "US"),
        ("USA", "US"),
        ("CANADA", "CA"),
        ("JAPAN", "JP"),
        ("TOKYO", "JP"),
        ("SINGAPORE", "SG"),
        ("KAZAKHSTAN", "KZ"),
        ("ALMATY", "KZ"),
        ("HONG KONG", "HK"),
        ("TAIWAN", "TW"),
        ("KOREA", "KR"),
        ("SEOUL", "KR"),
        ("AUSTRALIA", "AU"),
        ("SYDNEY", "AU"),
        ("BRAZIL", "BR"),
        ("INDIA", "IN"),
        ("UAE", "AE"),
        ("DUBAI", "AE"),
        ("ISRAEL", "IL"),
        ("CZECH", "CZ"),
        ("PRAGUE", "CZ"),
        ("ROMANIA", "RO"),
        ("BULGARIA", "BG"),
        ("NORWAY", "NO"),
        ("DENMARK", "DK"),
        ("HUNGARY", "HU"),
        ("PORTUGAL", "PT"),
        ("BELGIUM", "BE"),
        ("GREECE", "GR"),
        ("MOLDOVA", "MD"),
        ("BELARUS", "BY"),
        ("ARMENIA", "AM"),
        ("GEORGIA", "GE"),
        ("AZERBAIJAN", "AZ"),
        ("UZBEKISTAN", "UZ"),
        ("SERBIA", "RS"),
        ("SLOVAKIA", "SK"),
        ("CROATIA", "HR"),
        ("SLOVENIA", "SI"),
        ("IRELAND", "IE"),
        ("ICELAND", "IS"),
        ("CYPRUS", "CY"),
        ("LUXEMBOURG", "LU"),
        ("MEXICO", "MX"),
        ("ARGENTINA", "AR"),
        ("VIETNAM", "VN"),
        ("THAILAND", "TH"),
        ("INDONESIA", "ID"),
        ("MALAYSIA", "MY"),
        ("PHILIPPINES", "PH"),
        ("ALBANIA", "AL"),
        ("UKRAINE", "UA"),
        ("УКРАИНА", "UA"),
        ("НИДЕРЛАНДЫ", "NL"),
        ("ГОЛЛАНДИЯ", "NL"),
        ("ГЕРМАНИЯ", "DE"),
        ("ФИНЛЯНДИЯ", "FI"),
        ("ШВЕЦИЯ", "SE"),
        ("ПОЛЬША", "PL"),
        ("ФРАНЦИЯ", "FR"),
        ("ТУРЦИЯ", "TR"),
        ("ШВЕЙЦАРИЯ", "CH"),
        ("ВЕЛИКОБРИТАНИЯ", "GB"),
        ("АНГЛИЯ", "GB"),
        ("АВСТРИЯ", "AT"),
        ("ИТАЛИЯ", "IT"),
        ("ИСПАНИЯ", "ES"),
        ("ЭСТОНИЯ", "EE"),
        ("ЛАТВИЯ", "LV"),
        ("ЛИТВА", "LT"),
        ("ПОРТУГАЛИЯ", "PT"),
        ("БЕЛЬГИЯ", "BE"),
        ("ГРЕЦИЯ", "GR"),
        ("ЧЕХИЯ", "CZ"),
        ("РУМЫНИЯ", "RO"),
        ("БОЛГАРИЯ", "BG"),
        ("НОРВЕГИЯ", "NO"),
        ("ДАНИЯ", "DK"),
        ("ВЕНГРИЯ", "HU"),
        ("ИЗРАИЛЬ", "IL"),
        ("ОАЭ", "AE"),
        ("ИНДИЯ", "IN"),
        ("КОРЕЯ", "KR"),
        ("АВСТРАЛИЯ", "AU"),
        ("БРАЗИЛИЯ", "BR"),
        ("КАНАДА", "CA"),
        ("ГОНКОНГ", "HK"),
        ("ТАЙВАНЬ", "TW"),
        ("АРМЕНИЯ", "AM"),
        ("ГРУЗИЯ", "GE"),
        ("АЗЕРБАЙДЖАН", "AZ"),
        ("УЗБЕКИСТАН", "UZ"),
        ("БЕЛАРУСЬ", "BY"),
        ("МОЛДОВА", "MD"),
        ("СЕРБИЯ", "RS"),
        ("СЛОВАКИЯ", "SK"),
        ("ХОРВАТИЯ", "HR"),
        ("СЛОВЕНИЯ", "SI"),
        ("ИРЛАНДИЯ", "IE"),
        ("ИСЛАНДИЯ", "IS"),
        ("КИПР", "CY"),
        ("ЛЮКСЕМБУРГ", "LU"),
        ("МЕКСИКА", "MX"),
        ("АРГЕНТИНА", "AR"),
        ("ВЬЕТНАМ", "VN"),
        ("ТАИЛАНД", "TH"),
        ("ИНДОНЕЗИЯ", "ID"),
        ("МАЛАЙЗИЯ", "MY"),
        ("ФИЛИППИНЫ", "PH"),
        ("АЛБАНИЯ", "AL"),
        ("АМЕРИКА", "US"),
        ("США", "US"),
        ("ЯПОНИЯ", "JP"),
        ("СИНГАПУР", "SG"),
        ("КАЗАХСТАН", "KZ"),
        ("РОССИЯ", "RU"),
    ] {
        if upper.contains(kw) {
            return Some(cc.to_string());
        }
    }
    None
}

/// Redacts sensitive parts of a URL for logs/diagnostics (never prints query/path/tokens).
pub fn redact_url(raw: &str) -> String {
    match url::Url::parse(raw.trim()) {
        Ok(u) => format!(
            "{}://{}/***",
            u.scheme(),
            u.host_str().unwrap_or("<host>")
        ),
        Err(_) => "<redacted-url>".to_string(),
    }
}

/// Redacts sensitive outbound credentials inside JSON config preview.
pub fn redact_config_json(raw: &str) -> String {
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    redact_value(&mut val);
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw.to_string())
}

fn redact_value(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                let kl = k.to_ascii_lowercase();
                if matches!(
                    kl.as_str(),
                    "id" | "password" | "pass" | "auth" | "secretkey" | "presharedkey" | "publickey" | "shortid"
                ) {
                    if val.is_string() {
                        *val = serde_json::Value::String("***".to_string());
                        continue;
                    }
                }
                redact_value(val);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr.iter_mut() {
                redact_value(item);
            }
        }
        _ => {}
    }
}

pub fn normalize_windows_process_entry(entry: &str) -> Option<String> {
    let trimmed = entry.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("self/") || trimmed.eq_ignore_ascii_case("xray/") {
        return Some(trimmed.to_ascii_lowercase());
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.contains('/') {
        // Absolute path or folder (ending with /): keep .exe suffix for file paths
        Some(normalized)
    } else {
        // Process name: Xray strips .exe automatically, keep clean
        let name = normalized
            .strip_suffix(".exe")
            .or_else(|| normalized.strip_suffix(".EXE"))
            .unwrap_or(&normalized);
        Some(name.to_string())
    }
}

pub fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn now_epoch_seconds() -> i64 {
    chrono::Utc::now().timestamp()
}
