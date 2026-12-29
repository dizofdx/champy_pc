use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

#[derive(Debug, Clone)]
pub struct RunningProcessInfo {
    pub exe_name: String,
    pub path: String,
    pub pid: u32,
}

const SKIP_SYSTEM_EXES: &[&str] = &[
    "system",
    "registry",
    "memcompression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "idle",
];

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Enumerates active user/app processes on Windows, deduplicated by lowercase `.exe` name.
pub fn list_running_processes() -> Vec<RunningProcessInfo> {
    let mut map: BTreeMap<String, RunningProcessInfo> = BTreeMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return Vec::new();
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let name_len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&pe.szExeFile[..name_len]);
                let key = exe_name.to_ascii_lowercase();
                if !exe_name.is_empty()
                    && key.ends_with(".exe")
                    && !SKIP_SYSTEM_EXES.contains(&key.as_str())
                    && !map.contains_key(&key)
                {
                    let mut full_path = String::new();
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pe.th32ProcessID);
                    if !h.is_null() {
                        let mut buf = [0u16; 1024];
                        let mut len = buf.len() as u32;
                        if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
                            full_path = String::from_utf16_lossy(&buf[..len as usize]);
                        }
                        CloseHandle(h);
                    }
                    map.insert(
                        key,
                        RunningProcessInfo {
                            exe_name,
                            path: full_path,
                            pid: pe.th32ProcessID,
                        },
                    );
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    let mut out: Vec<RunningProcessInfo> = map.into_values().collect();
    out.sort_by(|a, b| a.exe_name.to_ascii_lowercase().cmp(&b.exe_name.to_ascii_lowercase()));
    out
}

/// Extracts a 16x16 RGBA icon for an `.exe` file using `SHGetFileInfoW` + `GetDIBits`.
pub fn extract_exe_icon_rgba(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    if !path.exists() {
        return None;
    }
    let pw = wide(&path.to_string_lossy());
    unsafe {
        let mut shfi: SHFILEINFOW = std::mem::zeroed();
        let ok = SHGetFileInfoW(
            pw.as_ptr(),
            0,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if ok == 0 || shfi.hIcon.is_null() {
            return None;
        }
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(shfi.hIcon, &mut ii) == 0 {
            DestroyIcon(shfi.hIcon);
            return None;
        }
        let size = 16i32;
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = size;
        bi.bmiHeader.biHeight = -size; // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;

        let mut buf = vec![0u8; (size * size * 4) as usize];
        let rows = if !ii.hbmColor.is_null() {
            GetDIBits(dc, ii.hbmColor, 0, size as u32, buf.as_mut_ptr().cast(), &mut bi, DIB_RGB_COLORS)
        } else {
            0
        };
        if !ii.hbmColor.is_null() {
            DeleteObject(ii.hbmColor);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask);
        }
        DeleteDC(dc);
        DestroyIcon(shfi.hIcon);

        if rows <= 0 {
            return None;
        }
        // BGRA -> RGBA
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Some((size as u32, size as u32, buf))
    }
}
