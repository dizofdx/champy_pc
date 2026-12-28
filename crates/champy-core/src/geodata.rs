use crate::link_utils::{decode_base64_utf8, decode_uri_component};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const MAX_HAPP_HEADER_CHARS: usize = 256 * 1024;
pub const MAX_GEODATA_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

const ROUTING_PREFIXES: &[&str] = &[
    "happ://routing/onadd/",
    "happ://routing/add/",
    "incy://routing/onadd/",
    "incy://routing/add/",
    "://routing/onadd/",
    "://routing/add/",
];

const REMOTE_PREFIXES: &[&str] = &[
    "happ://routing/onadd/",
    "happ://routing/add/",
    "incy://routing/onadd/",
    "incy://routing/add/",
    "incy://autorouting/onadd/",
    "incy://autorouting/add/",
    "://routing/onadd/",
    "://routing/add/",
    "://autorouting/onadd/",
    "://autorouting/add/",
];

pub struct GeodataSources;

impl GeodataSources {
    pub fn valid_filename(name: &str) -> bool {
        let len = name.len();
        if len < 5 || len > 84 || !name.ends_with(".dat") || name.contains("..") {
            return false;
        }
        let bytes = name.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() {
            return false;
        }
        bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    }

    pub fn validate_https_url(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 8192 {
            return None;
        }
        let parsed = url::Url::parse(trimmed).ok()?;
        if parsed.scheme() != "https" {
            return None;
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return None;
        }
        Some(parsed.to_string())
    }

    pub fn remote_profile_url(value: &str) -> Option<String> {
        let trimmed = value.trim();
        for prefix in REMOTE_PREFIXES {
            if trimmed.len() >= prefix.len() && trimmed[..prefix.len()].eq_ignore_ascii_case(prefix)
            {
                let payload = decode_uri_component(&trimmed[prefix.len()..]);
                return Self::validate_https_url(&payload);
            }
        }
        None
    }

    pub fn from_happ_header(header: &str) -> String {
        let trimmed = header.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_HAPP_HEADER_CHARS {
            return String::new();
        }
        Self::from_routing_body(trimmed)
    }

    pub fn from_routing_body(body: &str) -> String {
        let text = body.trim().trim_start_matches('\u{FEFF}');
        let mut payload = text.to_string();
        for prefix in ROUTING_PREFIXES {
            if text.len() >= prefix.len() && text[..prefix.len()].eq_ignore_ascii_case(prefix) {
                payload = decode_uri_component(&text[prefix.len()..]);
                break;
            }
        }
        let decoded = if payload.trim_start().starts_with('{') {
            payload
        } else {
            let Some(d) = decode_base64_utf8(&payload) else {
                return String::new();
            };
            d
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&decoded) else {
            return String::new();
        };
        let mut sources = BTreeMap::new();
        for (key, file) in [("geoipurl", "geoip.dat"), ("geositeurl", "geosite.dat")] {
            if let Some(url_str) = map
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .and_then(|(_, v)| v.as_str())
                .and_then(Self::validate_https_url)
            {
                sources.insert(file.to_string(), Value::String(url_str));
            }
        }
        if sources.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&sources).unwrap_or_default()
        }
    }

    pub fn from_config(config: &Value) -> String {
        let mut sources = BTreeMap::new();
        if let Some(assets) = config
            .get("geodata")
            .and_then(|v| v.get("assets"))
            .and_then(|v| v.as_array())
        {
            for entry in assets {
                let name = entry.get("file").and_then(|v| v.as_str()).unwrap_or("");
                let url = entry
                    .get("url")
                    .and_then(|v| v.as_str())
                    .and_then(Self::validate_https_url);
                if Self::valid_filename(name) {
                    if let Some(u) = url {
                        sources.insert(name.to_string(), Value::String(u));
                    }
                }
            }
        }
        if let Some(geox) = config.get("geox-url").and_then(|v| v.as_object()) {
            for key in ["geoip", "geosite"] {
                if let Some(u) = geox
                    .get(key)
                    .and_then(|v| v.as_str())
                    .and_then(Self::validate_https_url)
                {
                    sources
                        .entry(format!("{key}.dat"))
                        .or_insert_with(|| Value::String(u));
                }
            }
        }
        if sources.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&sources).unwrap_or_default()
        }
    }

    pub fn parse_safely(sources: &str) -> BTreeMap<String, String> {
        if sources.trim().is_empty() {
            return BTreeMap::new();
        }
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(sources) else {
            return BTreeMap::new();
        };
        let mut out = BTreeMap::new();
        for (k, v) in map {
            if Self::valid_filename(&k) {
                if let Some(u) = v.as_str().and_then(Self::validate_https_url) {
                    out.insert(k, u);
                }
            }
        }
        out
    }

    pub fn filename_for(url: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        format!("provider-{}.dat", hex::encode(hasher.finalize()))
    }

    pub fn rewrite_rule(rule: &Value, sources: &str) -> Value {
        let files = Self::parse_safely(sources);
        if files.is_empty() {
            return rule.clone();
        }
        let Some(obj) = rule.as_object() else {
            return rule.clone();
        };
        let mut out = obj.clone();
        for key in ["domain", "ip", "source"] {
            if let Some(val) = out.get_mut(key) {
                *val = remap_element(val, &files);
            }
        }
        Value::Object(out)
    }
}

fn remap_element(value: &Value, files: &BTreeMap<String, String>) -> Value {
    match value {
        Value::Array(arr) => Value::Array(arr.iter().map(|e| remap_element(e, files)).collect()),
        Value::String(text) => {
            let (name, cat) = if let Some(c) = text.strip_prefix("geosite:") {
                ("geosite.dat", c)
            } else if let Some(c) = text.strip_prefix("geoip:") {
                ("geoip.dat", c)
            } else if let Some(rest) = text.strip_prefix("ext:") {
                let Some((n, c)) = rest.split_once(':') else {
                    return value.clone();
                };
                (n, c)
            } else {
                return value.clone();
            };
            if let Some(url) = files.get(name) {
                Value::String(format!("ext:{}:{cat}", GeodataSources::filename_for(url)))
            } else {
                value.clone()
            }
        }
        _ => value.clone(),
    }
}
