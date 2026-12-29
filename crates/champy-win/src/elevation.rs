use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Owned handle to a spawned elevated helper process so the caller can detect early exits.
pub struct ElevatedProcess(HANDLE);
unsafe impl Send for ElevatedProcess {}

impl ElevatedProcess {
    pub fn has_exited(&self) -> bool {
        if self.0.is_null() {
            return false;
        }
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for ElevatedProcess {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceInstallState {
    NotInstalled,
    Stopped,
    Running,
}

pub fn query_service_state(service_name: &str) -> ServiceInstallState {
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return ServiceInstallState::NotInstalled;
        }
        let wname = wide(service_name);
        let svc = OpenServiceW(scm, wname.as_ptr(), SERVICE_QUERY_STATUS);
        if svc.is_null() {
            CloseServiceHandle(scm);
            return ServiceInstallState::NotInstalled;
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let state = if QueryServiceStatus(svc, &mut status) != 0 && status.dwCurrentState == SERVICE_RUNNING {
            ServiceInstallState::Running
        } else {
            ServiceInstallState::Stopped
        };
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        state
    }
}

/// Launches an executable elevated via UAC (`ShellExecuteExW("runas")`) with `SW_HIDE`.
/// Distinguishes `ERROR_CANCELLED` cleanly so UI shows a clear Russian message.
pub fn launch_elevated_hidden_with_handle(exe: &Path, args: &str) -> Result<ElevatedProcess, String> {
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(args);
    let dir = exe.parent().map(|p| wide(&p.to_string_lossy()));

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = params.as_ptr();
    sei.lpDirectory = dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
    sei.nShow = 0; // SW_HIDE

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err == ERROR_CANCELLED {
            return Err("Запуск TUN отменён (нужны права администратора)".to_string());
        }
        return Err(format!("Не удалось запустить helper с правами администратора (Win32 error {err})"));
    }
    Ok(ElevatedProcess(sei.hProcess))
}

pub fn launch_elevated_hidden(exe: &Path, args: &str) -> Result<(), String> {
    launch_elevated_hidden_with_handle(exe, args).map(|_| ())
}
