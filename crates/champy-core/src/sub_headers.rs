use crate::geodata::GeodataSources;
use crate::link_utils::{decode_base64_utf8, decode_uri_component};
use crate::model::{format_bytes_binary, UiLanguage};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

const BODY_KEYS: &[&str] = &[
    "subscription-userinfo",
    "profile-title",
    "profile-update-interval",
    "routing",
    "autorouting",
    "profile-logo",
    "support-url",
    "profile-web-page-url",
    "announce",
];

static CONTENT_DISP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:^|;)\s*filename(\*?)\s*=\s*("[^"]*"|[^;]+)"#).expect("valid regex")
});

#[derive(Debug, Clone, Default)]
pub struct SubscriptionMetadata {
    pub title: Option<String>,
    pub upload_bytes: i64,
    pub download_bytes: i64,
    pub total_bytes: i64,
    pub expire_epoch_seconds: i64,
    pub update_interval_hours: Option<u32>,
    pub geodata_sources: String,
    pub routing_profile_url: Option<String>,
    pub logo_url: Option<String>,
    pub support_url: Option<String>,
    pub web_page_url: Option<String>,
    pub announcement: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WidgetSubscriptionInfo {
    pub days_label: Option<String>,
    pub traffic_label: Option<String>,
    /// `None` for unlimited subscriptions (`total_bytes <= 0` and not expired) so UI NEVER shows a fake 100% bar.
    pub progress: Option<f32>,
    pub is_expired: bool,
}

pub fn body_parameter(line: &str) -> Option<(String, String)> {
    let comment = line.trim_start();
    if !comment.starts_with('#') {
        return None;
    }
    let sep = comment.find(':')?;
    let key = comment[1..sep].trim().to_ascii_lowercase();
    if !BODY_KEYS.contains(&key.as_str()) {
        return None;
    }
    Some((key, comment[sep + 1..].trim().to_string()))
}

pub fn parse_response(headers: &HashMap<String, Vec<String>>, text: &str) -> SubscriptionMetadata {
    let mut params: HashMap<String, Vec<String>> = HashMap::new();
    for line in text.lines() {
        if let Some((k, v)) = body_parameter(line) {
            if !v.trim().is_empty() {
                params.entry(k).or_insert_with(|| vec![v]);
            }
        }
    }
    for (k, vals) in headers {
        if vals.first().is_some_and(|v| !v.trim().is_empty()) {
            params.insert(k.to_ascii_lowercase(), vals.clone());
        }
    }
    parse_headers(&params)
}

pub fn parse_headers(headers: &HashMap<String, Vec<String>>) -> SubscriptionMetadata {
    let first = |name: &str| -> Option<String> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.first())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };

    let mut meta = SubscriptionMetadata::default();
    if let Some(ui) = first("subscription-userinfo") {
        let c = parse_userinfo(&ui);
        meta.upload_bytes = c.upload_bytes;
        meta.download_bytes = c.download_bytes;
        meta.total_bytes = c.total_bytes;
        meta.expire_epoch_seconds = c.expire_epoch_seconds;
    }
    if let Some(title) = first("profile-title").and_then(|v| parse_title(&v)) {
        meta.title = Some(title);
    }
    if meta.title.is_none() {
        if let Some(cd) = first("content-disposition") {
            meta.title = parse_filename(&cd);
        }
    }
    if let Some(h) = first("profile-update-interval").and_then(|v| parse_update_interval(&v)) {
        meta.update_interval_hours = Some(h);
    }
    let routing = first("routing");
    meta.routing_profile_url = first("autorouting")
        .as_deref()
        .and_then(GeodataSources::remote_profile_url)
        .or_else(|| routing.as_deref().and_then(GeodataSources::remote_profile_url));
    if let Some(r) = routing.as_deref() {
        meta.geodata_sources = GeodataSources::from_happ_header(r);
    }
    meta.logo_url = first("profile-logo").and_then(|v| sanitize_web_url(&v));
    meta.support_url = first("support-url").and_then(|v| sanitize_web_url(&v));
    meta.web_page_url = first("profile-web-page-url").and_then(|v| sanitize_web_url(&v));
    meta.announcement = first("announce").and_then(|v| parse_announcement(&v));
    meta
}

pub fn parse_userinfo(value: &str) -> SubscriptionMetadata {
    let mut m = SubscriptionMetadata::default();
    for part in value.split(';') {
        let Some(idx) = part.find('=') else {
            continue;
        };
        let key = part[..idx].trim().to_ascii_lowercase();
        let Ok(num) = part[idx + 1..].trim().parse::<i64>() else {
            continue;
        };
        match key.as_str() {
            "upload" => m.upload_bytes = num,
            "download" => m.download_bytes = num,
            "total" => m.total_bytes = num,
            "expire" => m.expire_epoch_seconds = num,
            _ => {}
        }
    }
    m
}

pub fn parse_title(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "base64:") {
        return decode_base64_utf8(rest)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
    let decoded = decode_uri_component(trimmed);
    let d = decoded.trim().to_string();
    if d.is_empty() { None } else { Some(d) }
}

pub fn parse_filename(value: &str) -> Option<String> {
    let mut fields: HashMap<String, String> = HashMap::new();
    for caps in CONTENT_DISP_RE.captures_iter(value) {
        let star = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let raw = caps
            .get(2)
            .map(|m| m.as_str().trim().trim_matches('"'))
            .unwrap_or("");
        fields.insert(star.to_string(), raw.to_string());
    }
    let name = if let Some(ext) = fields.get("*") {
        let parts: Vec<&str> = ext.splitn(3, '\'').collect();
        if parts.len() == 3 && parts[0].eq_ignore_ascii_case("utf-8") && !parts[2].is_empty() {
            decode_uri_component(parts[2])
        } else {
            fields.get("").cloned().unwrap_or_else(|| ext.clone())
        }
    } else {
        fields.get("").cloned()?
    };
    let clean = name
        .trim_end_matches(".txt")
        .trim_end_matches(".list")
        .trim()
        .to_string();
    if clean.is_empty() { None } else { Some(clean) }
}

pub fn parse_update_interval(value: &str) -> Option<u32> {
    let first = value.trim().split(';').next()?.trim();
    let hours = first.parse::<f64>().ok()?;
    if hours > 0.0 && hours.is_finite() {
        Some((hours as u32).max(1))
    } else {
        None
    }
}

pub fn sanitize_web_url(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 8192 {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    Some(parsed.to_string())
}

fn parse_announcement(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let text = if let Some(rest) = strip_prefix_ignore_ascii_case(trimmed, "base64:") {
        decode_base64_utf8(rest)?
    } else {
        trimmed.to_string()
    };
    let clean: String = text.trim().chars().take(4096).collect();
    if clean.is_empty() { None } else { Some(clean) }
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Formats subscription quota & expiry strictly following champy's rules:
/// when `total_bytes <= 0` and not expired, `progress` is `None` (no fake 100% bar).
pub fn format_subscription_info(
    upload_bytes: i64,
    download_bytes: i64,
    total_bytes: i64,
    expire_epoch_seconds: i64,
    now_epoch_seconds: i64,
    lang: UiLanguage,
) -> WidgetSubscriptionInfo {
    let used = upload_bytes.max(0).saturating_add(download_bytes.max(0));
    let seconds_left = if expire_epoch_seconds > 0 {
        expire_epoch_seconds.saturating_sub(now_epoch_seconds)
    } else {
        i64::MAX
    };
    let is_expired = expire_epoch_seconds > 0 && seconds_left <= 0;
    let days_label = if expire_epoch_seconds <= 0 {
        None
    } else if seconds_left <= 0 {
        Some(match lang {
            UiLanguage::Ru => "Истекла".to_string(),
            UiLanguage::En => "Expired".to_string(),
        })
    } else if seconds_left / 86_400 > 365 {
        Some("∞".to_string())
    } else if seconds_left / 86_400 >= 1 {
        let d = seconds_left / 86_400;
        Some(match lang {
            UiLanguage::Ru => format!("{d} дн."),
            UiLanguage::En => format!("{d} d left"),
        })
    } else {
        let h = (seconds_left / 3_600).max(1);
        Some(match lang {
            UiLanguage::Ru => format!("{h} ч."),
            UiLanguage::En => format!("{h} h left"),
        })
    };

    let traffic_label = if used > 0 || total_bytes > 0 {
        let unlimited = match lang {
            UiLanguage::Ru => "Безлимит",
            UiLanguage::En => "Unlimited",
        };
        let total_str = if total_bytes > 0 {
            format_bytes_binary(total_bytes)
        } else {
            unlimited.to_string()
        };
        Some(format!("{} / {total_str}", format_bytes_binary(used)))
    } else {
        None
    };

    let progress = if total_bytes > 0 {
        let rem = total_bytes.saturating_sub(used).max(0) as f32;
        Some((rem / total_bytes as f32).clamp(0.0, 1.0))
    } else if is_expired {
        Some(1.0)
    } else {
        None
    };

    WidgetSubscriptionInfo {
        days_label,
        traffic_label,
        progress,
        is_expired,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_hides_progress_bar() {
        let info = format_subscription_info(1024 * 1024 * 512, 0, 0, 0, 1_700_000_000, UiLanguage::Ru);
        assert_eq!(info.progress, None);
        assert!(!info.is_expired);
        assert!(info.traffic_label.unwrap().contains("Безлимит"));
        assert_eq!(info.days_label, None);
    }

    #[test]
    fn limited_computes_remaining_share() {
        let total = 100 * 1024 * 1024 * 1024_i64;
        let used = 25 * 1024 * 1024 * 1024_i64;
        let info = format_subscription_info(used, 0, total, 1_700_000_000 + 86_400 * 10, 1_700_000_000, UiLanguage::En);
        assert!((info.progress.unwrap() - 0.75).abs() < 0.001);
        assert_eq!(info.days_label.as_deref(), Some("10 d left"));
    }

    #[test]
    fn expired_sets_full_progress_and_flag() {
        let info = format_subscription_info(0, 0, 0, 1_600_000_000, 1_700_000_000, UiLanguage::Ru);
        assert!(info.is_expired);
        assert_eq!(info.progress, Some(1.0));
        assert_eq!(info.days_label.as_deref(), Some("Истекла"));
    }

    #[test]
    fn headers_override_body_comments() {
        let mut h = HashMap::new();
        h.insert(
            "subscription-userinfo".to_string(),
            vec!["upload=10; download=20; total=100; expire=1800000000".to_string()],
        );
        let body = "#profile-title: FromBody\n#subscription-userinfo: upload=999; download=999; total=1\n";
        let meta = parse_response(&h, body);
        assert_eq!(meta.title.as_deref(), Some("FromBody"));
        assert_eq!(meta.upload_bytes, 10);
        assert_eq!(meta.download_bytes, 20);
        assert_eq!(meta.total_bytes, 100);
    }
}
