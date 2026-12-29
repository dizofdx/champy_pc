use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SendMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    SW_SHOW, WM_COPYDATA,
};

const MUTEX_NAME: &str = r"Local\dizofdx_champy_pc_single_instance";
const ACTIVATE_EVENT_NAME: &str = r"Local\dizofdx_champy_pc_activate";
const WINDOW_TITLE: &str = "champy_pc";

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Holds the Windows Named Mutex and activation event for the primary app instance.
/// Dropped cleanly on exit so the next launch can become primary immediately.
pub struct SingleInstanceGuard {
    mutex: HANDLE,
    activate_event: HANDLE,
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    /// Attempts to acquire the per-session Named Mutex BEFORE creating any UI window.
    /// - Returns `Some(guard)` if this is the primary instance.
    /// - Returns `None` if another instance is already running (after signaling it to
    ///   unminimize, exit tray, and focus its window).
    pub fn acquire_or_signal_existing() -> Option<Self> {
        Self::acquire_or_signal_existing_with_uri(None)
    }

    /// Acquires the Single Instance mutex or forwards an optional URI argument to the
    /// already-running primary window via `WM_COPYDATA` before exiting.
    pub fn acquire_or_signal_existing_with_uri(uri: Option<&str>) -> Option<Self> {
        let mutex_w = wide(MUTEX_NAME);
        let event_w = wide(ACTIVATE_EVENT_NAME);

        unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 0, mutex_w.as_ptr());
            if mutex.is_null() {
                // Fail open if OS refuses mutex creation (very rare).
                let ev = CreateEventW(std::ptr::null(), 0, 0, event_w.as_ptr());
                return Some(Self {
                    mutex: std::ptr::null_mut(),
                    activate_event: ev,
                });
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Signal primary instance (even if hidden in system tray).
                let ev = OpenEventW(EVENT_MODIFY_STATE, 0, event_w.as_ptr());
                if !ev.is_null() {
                    let _ = SetEvent(ev);
                    CloseHandle(ev);
                }
                if let Some(u) = uri {
                    send_uri_copydata(u);
                }
                // Best-effort Win32 unminimize/focus if the window already exists & is visible.
                focus_existing_window_best_effort();
                CloseHandle(mutex);
                return None;
            }
            let ev = CreateEventW(std::ptr::null(), 0, 0, event_w.as_ptr());
            Some(Self {
                mutex,
                activate_event: ev,
            })
        }
    }

    /// Spawns a background waiter thread that invokes `on_activate` whenever a second
    /// launch signals the Named Event.
    pub fn spawn_activation_listener<F>(&self, on_activate: F)
    where
        F: Fn() + Send + 'static,
    {
        if self.activate_event.is_null() {
            return;
        }
        let raw_ev = self.activate_event as usize;
        std::thread::spawn(move || loop {
            let ev = raw_ev as HANDLE;
            let rc = unsafe { WaitForSingleObject(ev, INFINITE) };
            if rc != 0 {
                break;
            }
            on_activate();
        });
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.activate_event.is_null() {
                CloseHandle(self.activate_event);
                self.activate_event = std::ptr::null_mut();
            }
            if !self.mutex.is_null() {
                CloseHandle(self.mutex);
                self.mutex = std::ptr::null_mut();
            }
        }
    }
}

fn send_uri_copydata(uri: &str) {
    if uri.is_empty() || uri.len() > 16 * 1024 {
        return;
    }
    let title_w = wide(WINDOW_TITLE);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if !hwnd.is_null() {
            let cds = COPYDATASTRUCT {
                dwData: crate::window::COPYDATA_IMPORT_URI,
                cbData: uri.len() as u32,
                lpData: uri.as_ptr() as *mut std::ffi::c_void,
            };
            let _ = SendMessageW(
                hwnd,
                WM_COPYDATA,
                0,
                (&cds as *const COPYDATASTRUCT) as isize,
            );
        }
    }
}

fn focus_existing_window_best_effort() {
    let title_w = wide(WINDOW_TITLE);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if !hwnd.is_null() {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
}
