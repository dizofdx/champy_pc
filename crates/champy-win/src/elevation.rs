use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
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

/// Launches an executable elevated via UAC (`ShellExecuteW("runas")`) with `SW_HIDE`.
pub fn launch_elevated_hidden(exe: &Path, args: &str) -> Result<(), String> {
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(args);
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            0, // SW_HIDE
        ) as isize
    };
    if rc <= 32 {
        Err(format!("UAC launch declined or failed (ShellExecuteW={rc})"))
    } else {
        Ok(())
    }
}
