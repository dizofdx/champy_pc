use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_VALUE_NAME: &str = "champy_pc";

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn set_autostart(enabled: bool, exe_path: &std::path::Path) -> Result<(), String> {
    unsafe {
        let key_name = wide(RUN_KEY);
        let mut hkey = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if rc != 0 {
            return Err(format!("RegOpenKeyExW(Run) failed: {rc}"));
        }
        let val_name = wide(APP_VALUE_NAME);
        if enabled {
            let cmd = format!("\"{}\" --minimized", exe_path.display());
            let wcmd = wide(&cmd);
            let bytes = (wcmd.len() * std::mem::size_of::<u16>()) as u32;
            let rc2 = RegSetValueExW(hkey, val_name.as_ptr(), 0, REG_SZ, wcmd.as_ptr().cast(), bytes);
            RegCloseKey(hkey);
            if rc2 != 0 {
                return Err(format!("RegSetValueExW(Run) failed: {rc2}"));
            }
        } else {
            let _ = RegDeleteValueW(hkey, val_name.as_ptr());
            RegCloseKey(hkey);
        }
        Ok(())
    }
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let key_name = wide(RUN_KEY);
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val_name = wide(APP_VALUE_NAME);
        let mut len: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut len,
        );
        RegCloseKey(hkey);
        rc == 0 && len > 0
    }
}
