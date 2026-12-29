use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_MAINWINDOW, DWMSBT_NONE,
    DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowLongPtrW, IsZoomed, PostMessageW, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, GWL_STYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTCLIENT, HTCLOSE, HTLEFT, HTMAXBUTTON, HTMINBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    MINMAXINFO, NCCALCSIZE_PARAMS, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, WM_CLOSE, WM_COPYDATA, WM_GETMINMAXINFO,
    WM_HOTKEY, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP,
    WM_NCMOUSEMOVE, WM_POWERBROADCAST, WM_STYLECHANGING, WS_CAPTION, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

pub const COPYDATA_IMPORT_URI: usize = 0xC4A3_0001;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

#[derive(Debug, Clone)]
pub enum NativeWindowEvent {
    SystemResume,
    Hotkey(i32),
    ImportUri(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeBackdrop {
    None,
    Mica,
    Acrylic,
}

/// Physical client-pixel hit-test regions synced every UI frame so Win32
/// `WM_NCHITTEST` stays pixel-accurate across `zoom_factor` and per-monitor DPI changes.
#[derive(Debug, Clone, Default)]
pub struct HitTestRegions {
    pub titlebar_height_px: i32,
    pub resize_border_px: i32,
    /// `[left, top, right, bottom]` in physical client coordinates.
    pub drag_excluded: Vec<[i32; 4]>,
    pub min_btn: Option<[i32; 4]>,
    pub max_btn: Option<[i32; 4]>,
    pub close_btn: Option<[i32; 4]>,
    /// Tracks button currently hovered via non-client messages (e.g. Win11 Snap Layouts popup).
    pub nc_hovered: Option<NcButton>,
    pub nc_pressed: Option<NcButton>,
    /// Native Win32 events queued by the window subclass (resume, global hotkey, WM_COPYDATA URI).
    pub pending_events: Vec<NativeWindowEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcButton {
    Min,
    Max,
    Close,
}

fn contains(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

fn rect_from_logical(min_x: f32, min_y: f32, max_x: f32, max_y: f32, ppp: f32) -> [i32; 4] {
    [
        (min_x * ppp).round() as i32,
        (min_y * ppp).round() as i32,
        (max_x * ppp).round() as i32,
        (max_y * ppp).round() as i32,
    ]
}

pub fn make_hit_rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32, ppp: f32) -> [i32; 4] {
    rect_from_logical(min_x, min_y, max_x, max_y, ppp)
}

/// Applies Windows 11 rounded corners, immersive dark mode, and optional DWM frame margin
/// (`1` for native drop shadow on borderless windows, `-1` for full-window Mica/Acrylic).
pub fn apply_dwm_chrome(hwnd_raw: isize, dark: bool, full_sheet_glass: bool) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark_val as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&corner as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        let m = if full_sheet_glass { -1 } else { 1 };
        let margins = MARGINS {
            cxLeftWidth: m,
            cxRightWidth: m,
            cyTopHeight: m,
            cyBottomHeight: m,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

/// Sets Windows 11 `DWMWA_SYSTEMBACKDROP_TYPE` (Mica / Acrylic / None).
/// Returns `true` when the OS accepted the attribute (`Windows 11 22H2+`).
pub fn apply_system_backdrop(hwnd_raw: isize, backdrop: NativeBackdrop, dark: bool) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = hwnd_raw as HWND;
    let val = match backdrop {
        NativeBackdrop::None => DWMSBT_NONE,
        NativeBackdrop::Mica => DWMSBT_MAINWINDOW,
        NativeBackdrop::Acrylic => DWMSBT_TRANSIENTWINDOW,
    };
    let full_sheet = backdrop != NativeBackdrop::None;
    apply_dwm_chrome(hwnd_raw, dark, full_sheet);
    unsafe {
        // Ensure winit never leaves WS_CAPTION active (which paints native titlebar & buttons
        // underneath transparent Mica/Acrylic client areas).
        let old_style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let new_style = (old_style | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU) & !WS_CAPTION;
        if new_style != old_style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, new_style as isize);
            let _ = SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
        let hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&val as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        hr == 0
    }
}

/// Installs a Win32 `SetWindowSubclass` enabling borderless frameless rendering with
/// native Windows 11 shadows, rounded corners, Aero Snap, work-area-safe Maximize, and
/// Snap Layouts popup on hovering the custom Maximize button (`HTMAXBUTTON`).
pub fn install_snap_subclass(hwnd_raw: isize, regions: Arc<Mutex<HitTestRegions>>) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    let hwnd = hwnd_raw as HWND;
    unsafe {
        // Keep thick-frame & maximize/minimize styles (without visible titlebar caption)
        // so Windows Aero Snap, Win+Arrow, and Win11 Snap Layouts remain active.
        let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        style |= WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU;
        style &= !WS_CAPTION;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);

        let boxed = Box::new(regions);
        let ptr = Box::into_raw(boxed) as usize;
        let ok = SetWindowSubclass(hwnd, Some(snap_subclass_proc), 0xC4A3_9101, ptr);
        if ok == 0 {
            let _ = Box::from_raw(ptr as *mut Arc<Mutex<HitTestRegions>>);
            return false;
        }
        let _ = SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
        true
    }
}

pub fn is_window_maximized(hwnd_raw: isize) -> bool {
    if hwnd_raw == 0 {
        return false;
    }
    unsafe { IsZoomed(hwnd_raw as HWND) != 0 }
}

unsafe extern "system" fn snap_subclass_proc(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _uid: usize,
    dw_ref: usize,
) -> LRESULT {
    let regions_arc = unsafe { &*(dw_ref as *const Arc<Mutex<HitTestRegions>>) };
    match umsg {
        WM_STYLECHANGING => {
            if wparam == GWL_STYLE as usize {
                let st = unsafe { &mut *(lparam as *mut STYLESTRUCT) };
                st.styleNew = (st.styleNew | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_MINIMIZEBOX | WS_SYSMENU) & !WS_CAPTION;
                return 0;
            }
        }
        WM_NCCALCSIZE => {
            if wparam != 0 {
                // Adjust maximized rect strictly to monitor work area so the window
                // never clips off-screen or covers the taskbar.
                if unsafe { IsZoomed(hwnd) } != 0 {
                    let params = unsafe { &mut *(lparam as *mut NCCALCSIZE_PARAMS) };
                    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
                    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
                    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                    if unsafe { GetMonitorInfoW(monitor, &mut mi) } != 0 {
                        params.rgrc[0] = mi.rcWork;
                    }
                }
                return 0;
            }
        }
        WM_GETMINMAXINFO => {
            let res = unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) };
            let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if unsafe { GetMonitorInfoW(monitor, &mut mi) } != 0 {
                let work = mi.rcWork;
                let mon = mi.rcMonitor;
                mmi.ptMaxPosition.x = work.left - mon.left;
                mmi.ptMaxPosition.y = work.top - mon.top;
                mmi.ptMaxSize.x = work.right - work.left;
                mmi.ptMaxSize.y = work.bottom - work.top;
            }
            return res;
        }
        WM_NCHITTEST => {
            let sx = (lparam & 0xFFFF) as i16 as i32;
            let sy = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let mut pt = POINT { x: sx, y: sy };
            unsafe {
                ScreenToClient(hwnd, &mut pt);
            }
            let mut cr: RECT = unsafe { std::mem::zeroed() };
            unsafe {
                GetClientRect(hwnd, &mut cr);
            }
            let zoomed = unsafe { IsZoomed(hwnd) } != 0;
            if let Ok(r) = regions_arc.lock() {
                if !zoomed {
                    let b = r.resize_border_px.max(5);
                    let left = pt.x < b;
                    let right = pt.x >= cr.right - b;
                    let top = pt.y < b;
                    let bottom = pt.y >= cr.bottom - b;
                    if top && left {
                        return HTTOPLEFT as LRESULT;
                    }
                    if top && right {
                        return HTTOPRIGHT as LRESULT;
                    }
                    if bottom && left {
                        return HTBOTTOMLEFT as LRESULT;
                    }
                    if bottom && right {
                        return HTBOTTOMRIGHT as LRESULT;
                    }
                    if left {
                        return HTLEFT as LRESULT;
                    }
                    if right {
                        return HTRIGHT as LRESULT;
                    }
                    if top {
                        return HTTOP as LRESULT;
                    }
                    if bottom {
                        return HTBOTTOM as LRESULT;
                    }
                }
                if let Some(mb) = r.max_btn {
                    if contains(mb, pt.x, pt.y) {
                        return HTMAXBUTTON as LRESULT;
                    }
                }
                if let Some(mb) = r.min_btn {
                    if contains(mb, pt.x, pt.y) {
                        return HTMINBUTTON as LRESULT;
                    }
                }
                if let Some(cb) = r.close_btn {
                    if contains(cb, pt.x, pt.y) {
                        return HTCLOSE as LRESULT;
                    }
                }
                if pt.y >= 0 && pt.y < r.titlebar_height_px {
                    if !r.drag_excluded.iter().any(|ex| contains(*ex, pt.x, pt.y)) {
                        return HTCAPTION as LRESULT;
                    }
                }
            }
            return HTCLIENT as LRESULT;
        }
        WM_NCMOUSEMOVE => {
            let btn = match wparam as u32 {
                HTMINBUTTON => Some(NcButton::Min),
                HTMAXBUTTON => Some(NcButton::Max),
                HTCLOSE => Some(NcButton::Close),
                _ => None,
            };
            if let Ok(mut r) = regions_arc.lock() {
                r.nc_hovered = btn;
            }
            // Forward HTMAXBUTTON to DefSubclassProc so Windows 11 shows native Snap Layouts!
            if wparam as u32 == HTMAXBUTTON {
                return unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) };
            }
            return 0;
        }
        WM_NCLBUTTONDOWN => {
            let btn = match wparam as u32 {
                HTMINBUTTON => Some(NcButton::Min),
                HTMAXBUTTON => Some(NcButton::Max),
                HTCLOSE => Some(NcButton::Close),
                _ => None,
            };
            if let Some(b) = btn {
                if let Ok(mut r) = regions_arc.lock() {
                    r.nc_pressed = Some(b);
                }
                return 0;
            }
        }
        WM_NCLBUTTONUP => {
            let pressed = regions_arc.lock().ok().and_then(|mut r| r.nc_pressed.take());
            let hit = match wparam as u32 {
                HTMINBUTTON => Some(NcButton::Min),
                HTMAXBUTTON => Some(NcButton::Max),
                HTCLOSE => Some(NcButton::Close),
                _ => None,
            };
            if pressed.is_some() && pressed == hit {
                match hit.unwrap() {
                    NcButton::Min => unsafe {
                        ShowWindow(hwnd, SW_MINIMIZE);
                    },
                    NcButton::Max => unsafe {
                        if IsZoomed(hwnd) != 0 {
                            ShowWindow(hwnd, SW_RESTORE);
                        } else {
                            ShowWindow(hwnd, SW_MAXIMIZE);
                        }
                    },
                    NcButton::Close => unsafe {
                        PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    },
                }
                return 0;
            }
        }
        WM_POWERBROADCAST => {
            if matches!(wparam, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) {
                if let Ok(mut r) = regions_arc.lock() {
                    r.pending_events.push(NativeWindowEvent::SystemResume);
                }
            }
        }
        WM_HOTKEY => {
            if let Ok(mut r) = regions_arc.lock() {
                r.pending_events.push(NativeWindowEvent::Hotkey(wparam as i32));
            }
            return 0;
        }
        WM_COPYDATA => {
            let cds = unsafe { *(lparam as *const COPYDATASTRUCT) };
            if cds.dwData == COPYDATA_IMPORT_URI && !cds.lpData.is_null() && cds.cbData > 0 && cds.cbData <= 16 * 1024 {
                let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
                if let Ok(uri) = std::str::from_utf8(bytes) {
                    if let Ok(mut r) = regions_arc.lock() {
                        r.pending_events.push(NativeWindowEvent::ImportUri(uri.to_string()));
                    }
                    return 1;
                }
            }
            return 0;
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(snap_subclass_proc), 0xC4A3_9101) };
            let _ = unsafe { Box::from_raw(dw_ref as *mut Arc<Mutex<HitTestRegions>>) };
            return unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) };
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, umsg, wparam, lparam) }
}
