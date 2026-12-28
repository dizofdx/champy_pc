use crate::link_utils::decode_base64_utf8;
use crate::model::Profile;
use crate::parsers::{clash_yaml, links, singbox_json, xray_json};
use crate::sub_headers;
use std::collections::HashSet;

pub fn parse(body: &str) -> Vec<Profile> {
    let text = content_body(body);
    if let Some(first_content) = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
    {
        if first_content.eq_ignore_ascii_case("[Interface]") {
            return links::parse_wireguard_conf(&text).into_iter().collect();
        }
    }

    if let Some(profiles) = xray_json::parse(&text) {
        return dedup_by_config_identity(profiles);
    }
    if let Some(profiles) = singbox_json::parse(&text) {
        return dedup_by_link_key(profiles);
    }
    if let Some(profiles) = clash_yaml::parse(&text) {
        return dedup_by_link_key(profiles);
    }

    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let has_records = lines.iter().any(|l| l.starts_with('{') && l.ends_with('}'))
        && !lines.iter().any(|l| *l == "{" || *l == "[");

    let mut out = Vec::new();
    for line in lines {
        if has_records && line.starts_with('{') && line.ends_with('}') {
            if let Some(ps) = xray_json::parse(line) {
                out.extend(ps);
            }
        } else if let Some(p) = links::parse_http_proxy(line).or_else(|| links::parse_link(line)) {
            out.push(p);
        }
    }
    if has_records {
        dedup_by_config_identity(out)
    } else {
        dedup_by_link_key(out)
    }
}

pub fn is_nested_subscription_url(body: &str) -> Option<String> {
    let text = content_body(body);
    let mut non_empty = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let single = non_empty.next()?;
    if non_empty.next().is_some() {
        return None;
    }
    let lower = single.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return None;
    }
    if single.contains('@') && links::parse_http_proxy(single).is_some_and(|p| !p.username.is_empty()) {
        return None;
    }
    Some(single.to_string())
}

fn content_body(body: &str) -> String {
    let decoded = decode_body(body);
    decoded
        .lines()
        .filter(|line| sub_headers::body_parameter(line).is_none())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

pub fn decode_body(body: &str) -> String {
    let trimmed = body.trim().trim_start_matches('\u{FEFF}').trim();
    let payload = if trimmed.starts_with('#') {
        trimmed
            .lines()
            .skip_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    } else {
        trimmed.to_string()
    };
    if payload.is_empty()
        || payload.starts_with("//")
        || payload.starts_with("/*")
        || payload.starts_with('{')
        || payload.starts_with('[')
        || payload.contains("://")
        || payload.contains(':')
    {
        return trimmed.to_string();
    }
    let Some(decoded) = decode_base64_utf8(&payload) else {
        return trimmed.to_string();
    };
    let clean = decoded.trim().trim_start_matches('\u{FEFF}').trim();
    if clean.is_empty() || clean.contains('\u{FFFD}') {
        return trimmed.to_string();
    }
    if payload == trimmed {
        clean.to_string()
    } else {
        let headers = trimmed
            .lines()
            .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            .filter(|l| sub_headers::body_parameter(l).is_some())
            .collect::<Vec<_>>()
            .join("\n");
        if headers.is_empty() {
            clean.to_string()
        } else {
            format!("{headers}\n{clean}")
        }
    }
}

fn dedup_by_link_key(profiles: Vec<Profile>) -> Vec<Profile> {
    let mut seen = HashSet::new();
    profiles
        .into_iter()
        .filter(|p| seen.insert(p.link_key.clone()))
        .collect()
}

fn dedup_by_config_identity(profiles: Vec<Profile>) -> Vec<Profile> {
    let mut seen = HashSet::new();
    profiles
        .into_iter()
        .filter(|p| {
            let key = (
                p.link_key.clone(),
                p.remarks.clone(),
                p.routing_rules.clone(),
                p.geodata_sources.clone(),
                p.hidden,
            );
            seen.insert(key)
        })
        .collect()
}
