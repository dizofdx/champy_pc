use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};

pub const HOTKEY_ID_TOGGLE_VPN: i32 = 0xC4A1;
pub const HOTKEY_ID_FASTEST_SERVER: i32 = 0xC4A2;

/// Parses human-readable hotkey specs like `"Ctrl+Alt+V"`, `"Ctrl+Shift+F9"`, `"Win+Alt+C"`.
pub fn parse_hotkey(spec: &str) -> Option<(u32, u32)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut mods: u32 = MOD_NOREPEAT;
    let mut vk: Option<u32> = None;

    for raw_part in trimmed.split('+') {
        let p = raw_part.trim().to_ascii_uppercase();
        match p.as_str() {
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "ALT" => mods |= MOD_ALT,
            "SHIFT" => mods |= MOD_SHIFT,
            "WIN" | "SUPER" => mods |= MOD_WIN,
            "" => {}
            key if key.len() == 1 => {
                let b = key.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    vk = Some(b as u32);
                } else {
                    return None;
                }
            }
            "SPACE" => vk = Some(0x20),
            "TAB" => vk = Some(0x09),
            "ENTER" => vk = Some(0x0D),
            key if key.starts_with('F') => {
                if let Ok(n) = key[1..].parse::<u32>() {
                    if (1..=12).contains(&n) {
                        vk = Some(0x6F + n); // VK_F1 = 0x70
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    let key = vk?;
    // Require at least one modifier so ordinary typing keys are never hijacked globally.
    if (mods & (MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN)) == 0 {
        return None;
    }
    Some((mods, key))
}

pub fn register_global_hotkey(hwnd_raw: isize, id: i32, spec: &str) -> Result<bool, String> {
    if hwnd_raw == 0 {
        return Ok(false);
    }
    unregister_global_hotkey(hwnd_raw, id);
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let Some((mods, vk)) = parse_hotkey(trimmed) else {
        return Err(format!("Некорректный формат хоткея: «{trimmed}»"));
    };
    let ok = unsafe { RegisterHotKey(hwnd_raw as HWND, id, mods, vk) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err == 1409 {
            return Err(format!("Хоткей «{trimmed}» уже занят другой программой"));
        }
        return Err(format!("Не удалось зарегистрировать «{trimmed}» (код {err})"));
    }
    Ok(true)
}

pub fn unregister_global_hotkey(hwnd_raw: isize, id: i32) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        let _ = UnregisterHotKey(hwnd_raw as HWND, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_unmodified_hotkeys() {
        let (mods, vk) = parse_hotkey("Ctrl+Alt+V").expect("valid");
        assert!(mods & MOD_CONTROL != 0);
        assert!(mods & MOD_ALT != 0);
        assert_eq!(vk, b'V' as u32);
        assert!(parse_hotkey("Ctrl+Shift+F9").is_some());
        assert!(parse_hotkey("V").is_none());
        assert!(parse_hotkey("").is_none());
    }
}
