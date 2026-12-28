use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn read_windows_accent_rgb() -> Option<[u8; 3]> {
    // HKCU\SOFTWARE\Microsoft\Windows\DWM\ColorizationColor (0xAARRGGBB)
    let val = read_hkcu_dword(r"SOFTWARE\Microsoft\Windows\DWM", "ColorizationColor")
        .or_else(|| read_hkcu_dword(r"SOFTWARE\Microsoft\Windows\DWM", "AccentColor"))?;
    Some([
        ((val >> 16) & 0xFF) as u8,
        ((val >> 8) & 0xFF) as u8,
        (val & 0xFF) as u8,
    ])
}

pub fn is_windows_dark_mode() -> bool {
    // AppsUseLightTheme == 0 -> dark mode
    read_hkcu_dword(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .map(|v| v == 0)
    .unwrap_or(true)
}

fn read_hkcu_dword(subkey: &str, name: &str) -> Option<u32> {
    unsafe {
        let k = wide(subkey);
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let n = wide(name);
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            n.as_ptr(),
            std::ptr::null(),
            &mut kind,
            (&mut val as *mut u32).cast::<u8>(),
            &mut len,
        );
        RegCloseKey(hkey);
        if rc == 0 && kind == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }
}
