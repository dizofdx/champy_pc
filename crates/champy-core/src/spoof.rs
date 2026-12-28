use crate::model::{SpoofMode, UiLanguage};
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

/// Exact defaults ported from `d:\Antigravity\champy` (`HappSpoof.kt` / `SettingsStore.kt`).
pub const DEFAULT_HAPP_APP_VERSION: &str = "4.11.2";
pub const DEFAULT_INCY_APP_VERSION: &str = "4.0.1";
pub const LEGACY_HAPP_APP_VERSION: &str = "3.21.1";
pub const LEGACY_INCY_APP_VERSION: &str = "1.0";

pub const DEFAULT_OS: &str = "Android";
pub const DEFAULT_OS_VERSION: &str = "16";
pub const DEFAULT_DEVICE_MODEL: &str = "Pixel 7 Pro";
pub const DEFAULT_LOCALE: &str = "en";

pub const WINDOWS_DEFAULT_OS: &str = "Windows";
pub const WINDOWS_DEFAULT_OS_VERSION: &str = "11";
pub const WINDOWS_DEFAULT_DEVICE_MODEL: &str = "PC";

/// Native `OFF`-mode User-Agent matching `SubscriptionFetcher.kt`.
/// Keeps `v2rayNG` keyword so panels serve link lists / raw configs instead of Clash/sing-box YAML.
pub const NATIVE_USER_AGENT: &str = "Chumpy/1.0 (Android) v2rayNG/1.10";

/// Subscription response cap matching `SubscriptionFetcher.MAX_BODY_BYTES` (8 MiB).
pub const MAX_SUBSCRIPTION_BODY_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_SUBSCRIPTION_REDIRECTS: usize = 10;

const USER_ID_DIGITS: usize = 20;
const HWID_BYTES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpoofField {
    AppVersion,
    Language,
    OsName,
    OsVersion,
    DeviceModel,
    UserId,
    Hwid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SpoofSettings {
    pub mode: SpoofMode,
    pub send_hwid: bool,
    pub happ_app_version: String,
    pub incy_app_version: String,
    pub language: String,
    pub os_name: String,
    pub os_version: String,
    pub device_model: String,
    pub user_id: String,
    pub hwid: String,
}

impl Default for SpoofSettings {
    fn default() -> Self {
        Self {
            mode: SpoofMode::Happ,
            send_hwid: true,
            happ_app_version: DEFAULT_HAPP_APP_VERSION.to_string(),
            incy_app_version: DEFAULT_INCY_APP_VERSION.to_string(),
            language: String::new(),
            os_name: String::new(),
            os_version: String::new(),
            device_model: String::new(),
            user_id: String::new(),
            hwid: String::new(),
        }
    }
}

impl SpoofSettings {
    /// Generates a cryptographically random 20-digit user ID (first digit `1..=9`),
    /// unbiased via rejection sampling over OS CSPRNG bytes from `Uuid::new_v4()`.
    pub fn random_user_id() -> String {
        let mut out = String::with_capacity(USER_ID_DIGITS);
        let mut buf: Vec<u8> = Vec::with_capacity(32);
        while out.len() < USER_ID_DIGITS {
            if buf.is_empty() {
                buf.extend_from_slice(Uuid::new_v4().as_bytes());
            }
            let b = buf.pop().expect("non-empty buffer");
            if out.is_empty() {
                if b < 252 {
                    out.push((b'1' + (b % 9)) as char);
                }
            } else if b < 250 {
                out.push((b'0' + (b % 10)) as char);
            }
        }
        out
    }

    /// Generates a cryptographically random 16-character lowercase hex HWID (8 random bytes).
    pub fn random_hwid() -> String {
        let bytes = *Uuid::new_v4().as_bytes();
        hex::encode(&bytes[..HWID_BYTES])
    }

    /// Ensures `user_id` and `hwid` are populated once, fills blank identity defaults,
    /// and migrates legacy preset versions (`3.21.1` / `1.0`) matching `SettingsStore.kt`.
    /// Returns `true` if any field was modified and settings should be persisted.
    pub fn ensure_identity(&mut self, ui_lang: UiLanguage) -> bool {
        let mut changed = false;

        if self.happ_app_version.trim().is_empty() || self.happ_app_version.trim() == LEGACY_HAPP_APP_VERSION {
            self.happ_app_version = DEFAULT_HAPP_APP_VERSION.to_string();
            changed = true;
        }
        if self.incy_app_version.trim().is_empty() || self.incy_app_version.trim() == LEGACY_INCY_APP_VERSION {
            self.incy_app_version = DEFAULT_INCY_APP_VERSION.to_string();
            changed = true;
        }
        if self.language.trim().is_empty() {
            self.language = match ui_lang {
                UiLanguage::Ru => "ru",
                UiLanguage::En => DEFAULT_LOCALE,
            }
            .to_string();
            changed = true;
        }
        if self.os_name.trim().is_empty() {
            self.os_name = DEFAULT_OS.to_string();
            changed = true;
        }
        if self.os_version.trim().is_empty() {
            self.os_version = DEFAULT_OS_VERSION.to_string();
            changed = true;
        }
        if self.device_model.trim().is_empty() {
            self.device_model = DEFAULT_DEVICE_MODEL.to_string();
            changed = true;
        }
        if self.user_id.trim().is_empty() {
            self.user_id = Self::random_user_id();
            changed = true;
        }
        if self.hwid.trim().is_empty() {
            self.hwid = Self::random_hwid();
            changed = true;
        }
        changed
    }

    /// Generates a brand new random `user_id` and `hwid`.
    pub fn regenerate_identity(&mut self) {
        self.user_id = Self::random_user_id();
        self.hwid = Self::random_hwid();
    }

    pub fn active_app_version(&self) -> &str {
        match self.mode {
            SpoofMode::Incy => non_empty_or(&self.incy_app_version, DEFAULT_INCY_APP_VERSION),
            SpoofMode::Happ | SpoofMode::Off => non_empty_or(&self.happ_app_version, DEFAULT_HAPP_APP_VERSION),
        }
    }

    pub fn set_field(&mut self, field: SpoofField, raw: &str) {
        let trimmed = raw.trim();
        match field {
            SpoofField::AppVersion => match self.mode {
                SpoofMode::Incy => {
                    self.incy_app_version = if trimmed.is_empty() {
                        DEFAULT_INCY_APP_VERSION.to_string()
                    } else {
                        trimmed.to_string()
                    };
                }
                SpoofMode::Happ | SpoofMode::Off => {
                    self.happ_app_version = if trimmed.is_empty() {
                        DEFAULT_HAPP_APP_VERSION.to_string()
                    } else {
                        trimmed.to_string()
                    };
                }
            },
            SpoofField::Language => {
                self.language = if trimmed.is_empty() {
                    DEFAULT_LOCALE.to_string()
                } else {
                    trimmed.to_string()
                };
            }
            SpoofField::OsName => {
                self.os_name = if trimmed.is_empty() {
                    DEFAULT_OS.to_string()
                } else {
                    trimmed.to_string()
                };
            }
            SpoofField::OsVersion => {
                self.os_version = if trimmed.is_empty() {
                    DEFAULT_OS_VERSION.to_string()
                } else {
                    trimmed.to_string()
                };
            }
            SpoofField::DeviceModel => {
                self.device_model = if trimmed.is_empty() {
                    DEFAULT_DEVICE_MODEL.to_string()
                } else {
                    trimmed.to_string()
                };
            }
            SpoofField::UserId => {
                self.user_id = if trimmed.is_empty() {
                    Self::random_user_id()
                } else {
                    trimmed.to_string()
                };
            }
            SpoofField::Hwid => {
                self.hwid = if trimmed.is_empty() {
                    Self::random_hwid()
                } else {
                    trimmed.to_string()
                };
            }
        }
    }

    pub fn field_value(&self, field: SpoofField) -> &str {
        match field {
            SpoofField::AppVersion => self.active_app_version(),
            SpoofField::Language => &self.language,
            SpoofField::OsName => &self.os_name,
            SpoofField::OsVersion => &self.os_version,
            SpoofField::DeviceModel => &self.device_model,
            SpoofField::UserId => &self.user_id,
            SpoofField::Hwid => &self.hwid,
        }
    }

    pub fn apply_android_preset(&mut self) {
        self.os_name = DEFAULT_OS.to_string();
        self.os_version = DEFAULT_OS_VERSION.to_string();
        self.device_model = DEFAULT_DEVICE_MODEL.to_string();
    }

    pub fn apply_windows_preset(&mut self) {
        self.os_name = WINDOWS_DEFAULT_OS.to_string();
        self.os_version = WINDOWS_DEFAULT_OS_VERSION.to_string();
        self.device_model = WINDOWS_DEFAULT_DEVICE_MODEL.to_string();
    }

    pub fn apply_device_identity(
        &mut self,
        os_name: &str,
        os_version: &str,
        device_model: &str,
        language: &str,
        user_id: &str,
        hwid: &str,
    ) {
        self.os_name = os_name.to_string();
        self.os_version = os_version.to_string();
        self.device_model = device_model.to_string();
        self.language = language.to_string();
        self.user_id = user_id.to_string();
        self.hwid = hwid.to_string();
    }

    /// Fills any blank identity fields from the real PC identity (and migrates legacy versions).
    /// Returns `true` if settings changed and should be saved.
    pub fn ensure_identity_from_device(
        &mut self,
        ui_lang: UiLanguage,
        os_name: &str,
        os_version: &str,
        device_model: &str,
        language: &str,
        user_id: &str,
        hwid: &str,
    ) -> bool {
        let mut changed = false;
        if self.happ_app_version.trim().is_empty() || self.happ_app_version.trim() == LEGACY_HAPP_APP_VERSION {
            self.happ_app_version = DEFAULT_HAPP_APP_VERSION.to_string();
            changed = true;
        }
        if self.incy_app_version.trim().is_empty() || self.incy_app_version.trim() == LEGACY_INCY_APP_VERSION {
            self.incy_app_version = DEFAULT_INCY_APP_VERSION.to_string();
            changed = true;
        }
        if self.language.trim().is_empty() {
            self.language = if !language.trim().is_empty() {
                language.trim().to_string()
            } else {
                match ui_lang {
                    UiLanguage::Ru => "ru",
                    UiLanguage::En => DEFAULT_LOCALE,
                }
                .to_string()
            };
            changed = true;
        }
        if self.os_name.trim().is_empty() {
            self.os_name = non_empty_or(os_name, DEFAULT_OS).to_string();
            changed = true;
        }
        if self.os_version.trim().is_empty() {
            self.os_version = non_empty_or(os_version, DEFAULT_OS_VERSION).to_string();
            changed = true;
        }
        if self.device_model.trim().is_empty() {
            self.device_model = non_empty_or(device_model, DEFAULT_DEVICE_MODEL).to_string();
            changed = true;
        }
        if self.user_id.trim().is_empty() {
            self.user_id = if !user_id.trim().is_empty() {
                user_id.trim().to_string()
            } else {
                Self::random_user_id()
            };
            changed = true;
        }
        if self.hwid.trim().is_empty() {
            self.hwid = if !hwid.trim().is_empty() {
                hwid.trim().to_string()
            } else {
                Self::random_hwid()
            };
            changed = true;
        }
        changed
    }

    /// Safe summary for logs — NEVER contains `user_id`, `hwid`, or subscription URL.
    pub fn log_summary(&self) -> String {
        match self.mode {
            SpoofMode::Happ => format!("Spoofer: Happ, send_hwid={}", self.send_hwid),
            SpoofMode::Incy => format!("Spoofer: INCY, send_hwid={}", self.send_hwid),
            SpoofMode::Off => "Spoofer: Off".to_string(),
        }
    }

    /// Diagnostic summary of the exact outgoing spoof request headers for Core/App logs:
    /// includes active mode, exact `User-Agent`, and header **names** (never `x-hwid`/`X-Device-ID` values).
    pub fn diagnostic_summary(headers: &[(String, String)], mode: SpoofMode, send_hwid: bool) -> String {
        let ua = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("User-Agent"))
            .map(|(_, v)| v.as_str())
            .unwrap_or("<none>");
        let x_names: Vec<&str> = headers
            .iter()
            .map(|(k, _)| k.as_str())
            .filter(|k| k.len() >= 2 && k[..2].eq_ignore_ascii_case("x-"))
            .collect();
        format!(
            "mode={mode:?} send_hwid={send_hwid} UA=\"{ua}\" x-headers=[{}]",
            x_names.join(", ")
        )
    }

    /// Builds exact HTTP request headers matching `HappSpoof.headers()` and `SubscriptionFetcher.kt`.
    pub fn build_headers(&self, app_build_version: &str) -> Vec<(String, String)> {
        if self.mode == SpoofMode::Off {
            return vec![
                ("User-Agent".to_string(), NATIVE_USER_AGENT.to_string()),
                ("Accept".to_string(), "*/*".to_string()),
            ];
        }

        let incy = self.mode == SpoofMode::Incy;
        let client_name = if incy { "INCY" } else { "Happ" };
        let app_version = self.active_app_version();
        let os = non_empty_or(&self.os_name, DEFAULT_OS);
        let os_version = non_empty_or(&self.os_version, DEFAULT_OS_VERSION);
        let device_model = non_empty_or(&self.device_model, DEFAULT_DEVICE_MODEL);
        let locale = non_empty_or(&self.language, DEFAULT_LOCALE);
        let user_id = if self.user_id.trim().is_empty() {
            Self::random_user_id()
        } else {
            self.user_id.trim().to_string()
        };
        let build_ver = non_empty_or(app_build_version, "0.1.0");

        let mut headers = vec![
            (
                "User-Agent".to_string(),
                format!("{client_name}/{app_version}/{os}/Chumpy/{build_ver}/{user_id}"),
            ),
            ("x-device-locale".to_string(), locale.to_string()),
            ("x-device-os".to_string(), os.to_string()),
            ("x-ver-os".to_string(), os_version.to_string()),
            ("x-device-model".to_string(), device_model.to_string()),
            ("accept-encoding".to_string(), "gzip".to_string()),
        ];

        if self.send_hwid {
            let hwid = if self.hwid.trim().is_empty() {
                Self::random_hwid()
            } else {
                self.hwid.trim().to_string()
            };
            headers.push(("x-hwid".to_string(), hwid.clone()));
            if incy {
                headers.push(("X-Device-ID".to_string(), hwid));
            }
        }

        headers
    }
}

/// Normalizes a subscription URL matching `SubscriptionFetcher.normalizeUrl`:
/// bare hosts default to `https://`.
pub fn normalize_subscription_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://")
        || trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://")
    {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

/// Decides whether spoof headers (`User-Agent`, `x-hwid`, `X-Device-ID`, `x-device-*`)
/// should follow a redirect hop. Matches `d:\Antigravity\champy`'s OkHttp behavior:
/// preserves spoof headers across panel `301`/`302`/`303`/`307`/`308` redirects (even to
/// mirror/CDN domains) as long as the redirect does NOT downgrade `https://` to `http://`
/// and stays within `http`/`https`.
pub fn should_keep_spoof_headers_on_redirect(origin: &Url, target: &Url) -> bool {
    match (origin.scheme(), target.scheme()) {
        ("https", "https") => true,
        ("http", "http" | "https") => true,
        _ => false,
    }
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let t = value.trim();
    if t.is_empty() { fallback } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppSettings;
    use std::collections::HashMap;

    fn as_map(headers: Vec<(String, String)>) -> HashMap<String, String> {
        headers.into_iter().collect()
    }

    #[test]
    fn happ_headers_with_hwid() {
        let s = SpoofSettings {
            mode: SpoofMode::Happ,
            send_hwid: true,
            happ_app_version: "4.11.2".into(),
            incy_app_version: "4.0.1".into(),
            language: "ru".into(),
            os_name: "Android".into(),
            os_version: "16".into(),
            device_model: "TestPhone".into(),
            user_id: "10000000000000000001".into(),
            hwid: "0123456789abcdef".into(),
        };
        let h = as_map(s.build_headers("0.1.0"));
        assert_eq!(
            h.get("User-Agent").map(String::as_str),
            Some("Happ/4.11.2/Android/Chumpy/0.1.0/10000000000000000001")
        );
        assert_eq!(h.get("x-device-locale").map(String::as_str), Some("ru"));
        assert_eq!(h.get("x-device-os").map(String::as_str), Some("Android"));
        assert_eq!(h.get("x-ver-os").map(String::as_str), Some("16"));
        assert_eq!(h.get("x-device-model").map(String::as_str), Some("TestPhone"));
        assert_eq!(h.get("accept-encoding").map(String::as_str), Some("gzip"));
        assert_eq!(h.get("x-hwid").map(String::as_str), Some("0123456789abcdef"));
        assert!(!h.contains_key("X-Device-ID"));
    }

    #[test]
    fn happ_headers_without_hwid() {
        let s = SpoofSettings {
            mode: SpoofMode::Happ,
            send_hwid: false,
            user_id: "20000000000000000002".into(),
            hwid: "fedcba9876543210".into(),
            ..SpoofSettings::default()
        };
        let h = as_map(s.build_headers("0.1.0"));
        assert!(h.contains_key("User-Agent"));
        assert!(!h.contains_key("x-hwid"));
        assert!(!h.contains_key("X-Device-ID"));
    }

    #[test]
    fn incy_headers_include_x_device_id_only_when_send_hwid() {
        let mut s = SpoofSettings {
            mode: SpoofMode::Incy,
            send_hwid: true,
            user_id: "30000000000000000003".into(),
            hwid: "aabbccddeeff0011".into(),
            ..SpoofSettings::default()
        };
        let h = as_map(s.build_headers("0.1.0"));
        assert_eq!(
            h.get("User-Agent").map(String::as_str),
            Some("INCY/4.0.1/Android/Chumpy/0.1.0/30000000000000000003")
        );
        assert_eq!(h.get("x-hwid").map(String::as_str), Some("aabbccddeeff0011"));
        assert_eq!(h.get("X-Device-ID").map(String::as_str), Some("aabbccddeeff0011"));

        s.send_hwid = false;
        let h2 = as_map(s.build_headers("0.1.0"));
        assert!(!h2.contains_key("x-hwid"));
        assert!(!h2.contains_key("X-Device-ID"));
    }

    #[test]
    fn off_mode_sends_native_ua_and_no_x_headers() {
        let s = SpoofSettings {
            mode: SpoofMode::Off,
            send_hwid: true,
            user_id: "40000000000000000004".into(),
            hwid: "1122334455667788".into(),
            ..SpoofSettings::default()
        };
        let h = as_map(s.build_headers("0.1.0"));
        assert_eq!(h.get("User-Agent").map(String::as_str), Some(NATIVE_USER_AGENT));
        assert_eq!(h.get("Accept").map(String::as_str), Some("*/*"));
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn regenerate_identity_produces_valid_new_values() {
        let mut s = SpoofSettings::default();
        assert!(s.ensure_identity(UiLanguage::Ru));
        assert_eq!(s.language, "ru");

        let uid1 = s.user_id.clone();
        let hw1 = s.hwid.clone();
        assert_eq!(uid1.len(), 20);
        assert!(uid1.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(uid1.chars().next(), Some('0'));
        assert_eq!(hw1.len(), 16);
        assert!(hw1.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));

        s.regenerate_identity();
        assert_eq!(s.user_id.len(), 20);
        assert_ne!(s.user_id.chars().next(), Some('0'));
        assert_eq!(s.hwid.len(), 16);
        assert_ne!(s.user_id, uid1);
        assert_ne!(s.hwid, hw1);
    }

    #[test]
    fn preset_versions_stay_independent_and_migrate_legacy() {
        let mut s = SpoofSettings {
            happ_app_version: LEGACY_HAPP_APP_VERSION.into(),
            incy_app_version: LEGACY_INCY_APP_VERSION.into(),
            ..SpoofSettings::default()
        };
        assert!(s.ensure_identity(UiLanguage::En));
        assert_eq!(s.happ_app_version, DEFAULT_HAPP_APP_VERSION);
        assert_eq!(s.incy_app_version, DEFAULT_INCY_APP_VERSION);

        s.mode = SpoofMode::Happ;
        s.set_field(SpoofField::AppVersion, "4.99.0");
        assert_eq!(s.active_app_version(), "4.99.0");
        s.mode = SpoofMode::Incy;
        assert_eq!(s.active_app_version(), DEFAULT_INCY_APP_VERSION);
        s.mode = SpoofMode::Happ;
        assert_eq!(s.active_app_version(), "4.99.0");
    }

    #[test]
    fn log_summary_never_exposes_identifiers() {
        let s = SpoofSettings {
            mode: SpoofMode::Incy,
            send_hwid: true,
            user_id: "98765432109876543210".into(),
            hwid: "deadbeefcafebabe".into(),
            ..SpoofSettings::default()
        };
        let summary = s.log_summary();
        assert_eq!(summary, "Spoofer: INCY, send_hwid=true");
        assert!(!summary.contains(&s.user_id));
        assert!(!summary.contains(&s.hwid));
    }

    #[test]
    fn serde_default_backward_compatible_with_old_settings_json() {
        let old = r#"{"connection":{"spoof_mode":"off","http_port":10809}}"#;
        let parsed: AppSettings = serde_json::from_str(old).expect("deserialize old settings");
        assert_eq!(parsed.connection.spoof_mode, SpoofMode::Off);
        assert_eq!(parsed.connection.spoof.happ_app_version, DEFAULT_HAPP_APP_VERSION);
        assert_eq!(parsed.connection.spoof.incy_app_version, DEFAULT_INCY_APP_VERSION);
        assert!(parsed.connection.spoof.send_hwid);
    }

    #[test]
    fn redirect_header_policy_preserves_https_and_blocks_downgrade() {
        let https_a = Url::parse("https://sub.example.com/path").unwrap();
        let https_b = Url::parse("https://mirror.panel-cdn.org/sub").unwrap();
        let http_downgrade = Url::parse("http://insecure.example.com/sub").unwrap();
        let http_a = Url::parse("http://local.panel/sub").unwrap();
        assert!(should_keep_spoof_headers_on_redirect(&https_a, &https_b));
        assert!(!should_keep_spoof_headers_on_redirect(&https_a, &http_downgrade));
        assert!(should_keep_spoof_headers_on_redirect(&http_a, &https_b));
    }

    #[test]
    fn diagnostic_summary_omits_hwid_value() {
        let s = SpoofSettings {
            mode: SpoofMode::Incy,
            send_hwid: true,
            user_id: "50000000000000000005".into(),
            hwid: "a1b2c3d4e5f60718".into(),
            ..SpoofSettings::default()
        };
        let headers = s.build_headers("0.1.0");
        let diag = SpoofSettings::diagnostic_summary(&headers, s.mode, s.send_hwid);
        assert!(diag.contains("INCY/4.0.1/Android/Chumpy/0.1.0/50000000000000000005"));
        assert!(diag.contains("x-hwid"));
        assert!(diag.contains("X-Device-ID"));
        assert!(!diag.contains(&s.hwid));
    }
}
