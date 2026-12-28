use champy_core::model::WinInetSnapshot;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Networking::WinInet::{
    InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
};

const INTERNET_SETTINGS_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn capture_wininet_snapshot() -> Result<WinInetSnapshot, String> {
    unsafe {
        let key_name = wide(INTERNET_SETTINGS_KEY);
        let mut hkey = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_READ, &mut hkey);
        if rc != 0 {
            return Err(format!("RegOpenKeyExW(Internet Settings) failed: {rc}"));
        }
        let proxy_enable = query_dword(hkey, "ProxyEnable").unwrap_or(0);
        let proxy_server = query_sz(hkey, "ProxyServer");
        let proxy_override = query_sz(hkey, "ProxyOverride");
        RegCloseKey(hkey);
        Ok(WinInetSnapshot {
            proxy_enable,
            proxy_server,
            proxy_override,
        })
    }
}

pub fn enable_system_proxy(http_port: u16, bypass_lan: bool) -> Result<(), String> {
    let server = format!("http=127.0.0.1:{http_port};https=127.0.0.1:{http_port}");
    let override_list = if bypass_lan {
        "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>"
    } else {
        "localhost;127.*;<local>"
    };
    apply_snapshot(&WinInetSnapshot {
        proxy_enable: 1,
        proxy_server: Some(server),
        proxy_override: Some(override_list.to_string()),
    })
}

pub fn restore_wininet_snapshot(snapshot: &WinInetSnapshot) -> Result<(), String> {
    apply_snapshot(snapshot)
}

fn apply_snapshot(snap: &WinInetSnapshot) -> Result<(), String> {
    unsafe {
        let key_name = wide(INTERNET_SETTINGS_KEY);
        let mut hkey = std::ptr::null_mut();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_WRITE, &mut hkey);
        if rc != 0 {
            return Err(format!("RegOpenKeyExW write failed: {rc}"));
        }
        set_dword(hkey, "ProxyEnable", snap.proxy_enable)?;
        match &snap.proxy_server {
            Some(s) => set_sz(hkey, "ProxyServer", s)?,
            None => delete_val(hkey, "ProxyServer"),
        }
        match &snap.proxy_override {
            Some(s) => set_sz(hkey, "ProxyOverride", s)?,
            None => delete_val(hkey, "ProxyOverride"),
        }
        RegCloseKey(hkey);

        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null(), 0);
        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
        Ok(())
    }
}

unsafe fn query_dword(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str) -> Option<u32> {
    let wname = wide(name);
    let mut val: u32 = 0;
    let mut len: u32 = std::mem::size_of::<u32>() as u32;
    let mut kind: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            std::ptr::null(),
            &mut kind,
            (&mut val as *mut u32).cast::<u8>(),
            &mut len,
        )
    };
    if rc == 0 && kind == REG_DWORD {
        Some(val)
    } else {
        None
    }
}

unsafe fn query_sz(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str) -> Option<String> {
    let wname = wide(name);
    let mut len: u32 = 0;
    let mut kind: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if rc != 0 || kind != REG_SZ || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize / 2) + 1];
    let rc2 = unsafe {
        RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            std::ptr::null(),
            &mut kind,
            buf.as_mut_ptr().cast::<u8>(),
            &mut len,
        )
    };
    if rc2 != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

unsafe fn set_dword(
    hkey: windows_sys::Win32::System::Registry::HKEY,
    name: &str,
    val: u32,
) -> Result<(), String> {
    let wname = wide(name);
    let rc = unsafe {
        RegSetValueExW(
            hkey,
            wname.as_ptr(),
            0,
            REG_DWORD,
            (&val as *const u32).cast::<u8>(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    if rc != 0 {
        Err(format!("RegSetValueExW({name}) failed: {rc}"))
    } else {
        Ok(())
    }
}

unsafe fn set_sz(
    hkey: windows_sys::Win32::System::Registry::HKEY,
    name: &str,
    val: &str,
) -> Result<(), String> {
    let wname = wide(name);
    let wval = wide(val);
    let bytes_len = (wval.len() * std::mem::size_of::<u16>()) as u32;
    let rc = unsafe { RegSetValueExW(hkey, wname.as_ptr(), 0, REG_SZ, wval.as_ptr().cast::<u8>(), bytes_len) };
    if rc != 0 {
        Err(format!("RegSetValueExW({name}) failed: {rc}"))
    } else {
        Ok(())
    }
}

unsafe fn delete_val(hkey: windows_sys::Win32::System::Registry::HKEY, name: &str) {
    let wname = wide(name);
    unsafe {
        let _ = RegDeleteValueW(hkey, wname.as_ptr());
    }
}
