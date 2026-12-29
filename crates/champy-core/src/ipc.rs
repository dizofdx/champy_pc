use crate::geodata::GeodataSources;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

pub const DEFAULT_SERVICE_NAME: &str = "ChampyVpnService";
pub const DEFAULT_SERVICE_PIPE: &str = r"\\.\pipe\champy_pc_tun_v1";

/// Strict RPC whitelist for privileged `champy-service` / `champy-helper`.
/// Never accepts arbitrary executable paths or CLI flags.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ServiceRequest {
    Ping,
    GetStatus,
    StartTun {
        config_json: String,
        api_port: u16,
        #[serde(default)]
        kill_switch_enabled: bool,
        #[serde(default)]
        bypass_lan: bool,
        #[serde(default)]
        server_endpoints: Vec<String>,
    },
    SetKillSwitch {
        enabled: bool,
        bypass_lan: bool,
        #[serde(default)]
        server_endpoints: Vec<String>,
    },
    StopTun,
    GetLogs,
    AddOutbound {
        outbound_json: String,
        inbound_json: String,
        rule_json: String,
    },
    RemoveProbeTag {
        inbound_tag: String,
        outbound_tag: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ServiceResponse {
    Ok {
        #[serde(default)]
        message: String,
    },
    Status {
        running: bool,
        pid: Option<u32>,
        api_port: Option<u16>,
        uptime_secs: u64,
        #[serde(default)]
        kill_switch_active: bool,
    },
    Logs {
        lines: Vec<String>,
    },
    Error {
        message: String,
    },
}

/// Validates that an untrusted Xray JSON sent from the unprivileged UI over Named Pipe
/// obeys privilege boundaries:
/// - `api.listen` MUST be strictly `127.0.0.1:<port>`
/// - every `inbound.listen` (except `tun`) MUST be `127.0.0.1`
/// - every `ext:<file>:...` geodata reference stays strictly inside `allowed_asset_dir`
///   with a valid `.dat` filename (no path traversal / UNC paths).
pub fn validate_tun_config_json(
    config_json: &str,
    expected_api_port: u16,
    allowed_asset_dir: &Path,
) -> Result<(), String> {
    if config_json.len() > 2 * 1024 * 1024 {
        return Err("Config JSON exceeds 2 MiB limit".to_string());
    }
    let val: Value = serde_json::from_str(config_json).map_err(|e| format!("invalid JSON: {e}"))?;
    let obj = val.as_object().ok_or("Config root must be JSON object")?;

    if let Some(api) = obj.get("api").and_then(Value::as_object) {
        let listen = api
            .get("listen")
            .and_then(Value::as_str)
            .ok_or("api.listen must be set to loopback")?;
        let expected = format!("127.0.0.1:{expected_api_port}");
        if listen != expected {
            return Err(format!("api.listen must equal {expected}"));
        }
    } else {
        return Err("Missing api block".to_string());
    }

    if let Some(inbounds) = obj.get("inbounds").and_then(Value::as_array) {
        for ib in inbounds {
            let proto = ib.get("protocol").and_then(Value::as_str).unwrap_or("");
            if proto != "tun" {
                let listen = ib.get("listen").and_then(Value::as_str).unwrap_or("");
                if listen != "127.0.0.1" {
                    return Err(format!("Non-TUN inbound ({proto}) must listen on 127.0.0.1"));
                }
            }
        }
    }

    // Reject any path traversal in ext: geodata references inside routing rules.
    if let Some(rules) = obj
        .get("routing")
        .and_then(|r| r.get("rules"))
        .and_then(Value::as_array)
    {
        for rule in rules {
            for field in ["domain", "ip", "source"] {
                if let Some(arr) = rule.get(field).and_then(Value::as_array) {
                    for entry in arr.iter().filter_map(Value::as_str) {
                        if let Some(rest) = entry.strip_prefix("ext:") {
                            let file = rest.split(':').next().unwrap_or("");
                            if !GeodataSources::valid_filename(file) {
                                return Err(format!("Invalid geodata filename in ext: rule: {file}"));
                            }
                            let resolved = safe_join_asset(allowed_asset_dir, file)?;
                            if !resolved.exists() {
                                return Err(format!("Missing validated geodata asset: {file}"));
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn safe_join_asset(base: &Path, filename: &str) -> Result<PathBuf, String> {
    if !GeodataSources::valid_filename(filename) {
        return Err("Invalid asset filename".to_string());
    }
    let p = Path::new(filename);
    if p.components().count() != 1 || !matches!(p.components().next(), Some(Component::Normal(_))) {
        return Err("Path traversal rejected".to_string());
    }
    Ok(base.join(filename))
}
