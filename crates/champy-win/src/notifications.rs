use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE,
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn copy_utf16(dst: &mut [u16], src: &str) {
    let encoded: Vec<u16> = src.encode_utf16().collect();
    let max_len = dst.len().saturating_sub(1);
    let n = encoded.len().min(max_len);
    dst[..n].copy_from_slice(&encoded[..n]);
    dst[n] = 0;
}

/// Shows a native Windows notification balloon via `Shell_NotifyIconW(NIF_INFO)`
/// on a transient message-only window (`zero` external crates, no PowerShell spawning).
pub fn show_balloon_notification(title: &str, body: &str) {
    let t = title.to_string();
    let b = body.to_string();
    std::thread::spawn(move || unsafe {
        let cls = wide("STATIC");
        let wname = wide("champy_pc_notify");
        let hwnd: HWND = CreateWindowExW(
            0,
            cls.as_ptr(),
            wname.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 0xC4A0;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        copy_utf16(&mut nid.szInfoTitle, &t);
        copy_utf16(&mut nid.szInfo, &b);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        std::thread::sleep(std::time::Duration::from_millis(6000));
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        DestroyWindow(hwnd);
    });
}
