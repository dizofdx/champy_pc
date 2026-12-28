use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY,
    REG_SZ,
};

/// Real identity collected from the current Windows PC.
/// `hwid` and `user_id` are deterministically derived via domain-separated SHA-256 of
/// `MachineGuid` — raw `MachineGuid` is never stored, returned, or logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub os_name: String,
    pub os_version: String,
    pub device_model: String,
    pub language: String,
    pub user_id: String,
    pub hwid: String,
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn read_device_identity() -> DeviceIdentity {
    let os_version = read_windows_version();
    let device_model = read_device_model();
    let language = read_windows_language();
    let machine_seed = read_machine_guid()
        .unwrap_or_else(|| format!("{}:{device_model}:{os_version}", env_computer_name()));

    DeviceIdentity {
        os_name: "Windows".to_string(),
        os_version,
        device_model,
        language,
        user_id: derive_user_id(&machine_seed),
        hwid: derive_hwid(&machine_seed),
    }
}

fn read_windows_version() -> String {
    if let Some(build_str) = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    ) {
        if let Ok(build) = build_str.trim().parse::<u32>() {
            if build >= 22000 {
                return "11".to_string();
            }
            if build >= 10240 {
                return "10".to_string();
            }
        }
    }
    if let Some(prod) = read_hklm_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    ) {
        if prod.contains("11") {
            return "11".to_string();
        }
        if prod.contains("10") {
            return "10".to_string();
        }
    }
    "11".to_string()
}

fn read_device_model() -> String {
    let candidates = [
        read_hklm_string(r"HARDWARE\DESCRIPTION\System\BIOS", "SystemProductName"),
        read_hklm_string(r"HARDWARE\DESCRIPTION\System\BIOS", "BaseBoardProduct"),
        Some(env_computer_name()),
    ];
    for c in candidates.into_iter().flatten() {
        let trimmed = c.trim();
        if is_useful_model_name(trimmed) {
            return trimmed.to_string();
        }
    }
    "Windows PC".to_string()
}

fn is_useful_model_name(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "system product name"
            | "to be filled by o.e.m."
            | "default string"
            | "not specified"
            | "none"
            | "unknown"
            | "invalid"
            | "n/a"
    )
}

fn env_computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows-PC".to_string())
}

fn read_windows_language() -> String {
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 {
        let end = (len as usize - 1).min(buf.len());
        let locale = String::from_utf16_lossy(&buf[..end]);
        let code: String = locale
            .split(['-', '_'])
            .next()
            .unwrap_or("en")
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(2)
            .collect::<String>()
            .to_ascii_lowercase();
        if code.len() == 2 {
            return code;
        }
    }
    "en".to_string()
}

fn read_machine_guid() -> Option<String> {
    read_hklm_string(r"SOFTWARE\Microsoft\Cryptography", "MachineGuid")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_hklm_string(subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let k = wide(subkey);
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        ) != 0
        {
            return None;
        }
        let n = wide(name);
        let mut kind: u32 = 0;
        let mut bytes_len: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            n.as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut bytes_len,
        );
        if rc != 0 || kind != REG_SZ || bytes_len == 0 || bytes_len > 4096 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; bytes_len as usize];
        let rc2 = RegQueryValueExW(
            hkey,
            n.as_ptr(),
            std::ptr::null(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut bytes_len,
        );
        RegCloseKey(hkey);
        if rc2 != 0 || kind != REG_SZ {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        let s = String::from_utf16_lossy(&u16s).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

/// 16 lowercase hex chars (8 bytes) matching HappSpoof.randomHwid() shape.
fn derive_hwid(seed: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"champy_pc:hwid:");
    h.update(seed.as_bytes());
    let digest = h.finalize();
    hex::encode(&digest[..8])
}

/// 20 decimal digits (first digit 1..=9) matching HappSpoof.randomUserId() shape.
fn derive_user_id(seed: &str) -> String {
    let mut out = String::with_capacity(20);
    let mut counter: u32 = 0;
    while out.len() < 20 {
        let mut h = Sha256::new();
        h.update(b"champy_pc:uid:");
        h.update(counter.to_le_bytes());
        h.update(seed.as_bytes());
        counter += 1;
        for b in h.finalize() {
            if out.len() >= 20 {
                break;
            }
            if out.is_empty() {
                if b < 252 {
                    out.push((b'1' + (b % 9)) as char);
                }
            } else if b < 250 {
                out.push((b'0' + (b % 10)) as char);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_windows_device_identity_without_placeholders() {
        let id = read_device_identity();
        assert_eq!(id.os_name, "Windows");
        assert!(!id.os_version.is_empty());
        assert!(!id.device_model.is_empty());
        assert_ne!(id.device_model, "SM-A556E");
        assert_ne!(id.device_model, "Pixel 7 Pro");
        assert_eq!(id.language.len(), 2);
        assert!(id.language.chars().all(|c| c.is_ascii_lowercase()));

        assert_eq!(id.hwid.len(), 16);
        assert!(id.hwid.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
        assert_ne!(id.hwid, "127dafb6198879b6");

        assert_eq!(id.user_id.len(), 20);
        assert!(id.user_id.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(id.user_id.chars().next(), Some('0'));
        assert_ne!(id.user_id, "12939729374695977313");

        // Must be deterministic on repeated calls for this PC.
        let id2 = read_device_identity();
        assert_eq!(id, id2);
    }

    #[test]
    fn filters_generic_bios_placeholders() {
        assert!(!is_useful_model_name("System Product Name"));
        assert!(!is_useful_model_name("To be filled by O.E.M."));
        assert!(!is_useful_model_name("Default string"));
        assert!(is_useful_model_name("A320MH"));
    }
}
