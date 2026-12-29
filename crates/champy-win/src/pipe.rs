use champy_core::ipc::{ServiceRequest, ServiceResponse};
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Returns the string SID (`S-1-5-21-...`) of the current process token user.
pub fn current_user_sid() -> Result<String, String> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err("OpenProcessToken failed".to_string());
        }
        let mut needed: u32 = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), needed, &mut needed);
        CloseHandle(token);
        if ok == 0 {
            return Err("GetTokenInformation(TokenUser) failed".to_string());
        }
        let user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut str_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut str_ptr) == 0 || str_ptr.is_null() {
            return Err("ConvertSidToStringSidW failed".to_string());
        }
        let mut len = 0usize;
        while *str_ptr.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(str_ptr, len));
        LocalFree(str_ptr.cast());
        Ok(sid)
    }
}

/// Creates a Named Pipe server restricted via SDDL DACL strictly to:
/// `SYSTEM` (`SY`), `Administrators` (`BA`), and optional specific interactive user SID,
/// with Medium Mandatory Integrity Label (`ME`) so a non-elevated Medium-integrity UI
/// process can open and write to the elevated helper/service pipe.
/// Always passes `PIPE_REJECT_REMOTE_CLIENTS`.
pub fn create_secure_pipe(pipe_name: &str, allowed_user_sid: Option<&str>) -> Result<HANDLE, String> {
    let base_dacl = match allowed_user_sid {
        Some(sid) if !sid.trim().is_empty() && sid.starts_with("S-1-") => {
            format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;{})", sid.trim())
        }
        _ => "D:P(A;;GA;;;SY)(A;;GA;;;BA)".to_string(),
    };
    let sddl_with_ml = format!("{base_dacl}S:(ML;;NW;;;ME)");

    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let wsddl = wide(&sddl_with_ml);
        let ok_ml = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wsddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        );
        if ok_ml == 0 {
            let wsddl_fallback = wide(&base_dacl);
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wsddl_fallback.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            ) == 0
            {
                let err = GetLastError();
                return Err(format!(
                    "ConvertStringSecurityDescriptorToSecurityDescriptorW failed (err={err})"
                ));
            }
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let wname = wide(pipe_name);
        let handle = CreateNamedPipeW(
            wname.as_ptr(),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &sa,
        );
        let create_err = GetLastError();
        LocalFree(sd.cast());
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return Err(format!("CreateNamedPipeW failed (err={create_err})"));
        }
        Ok(handle)
    }
}

pub fn read_line_from_pipe(handle: HANDLE) -> Result<Option<String>, String> {
    let mut bytes = Vec::with_capacity(256);
    let mut ch = [0u8; 1];
    loop {
        let mut read: u32 = 0;
        let ok = unsafe { ReadFile(handle, ch.as_mut_ptr(), 1, &mut read, std::ptr::null_mut()) };
        if ok == 0 || read == 0 {
            if bytes.is_empty() {
                return Ok(None);
            }
            break;
        }
        if ch[0] == b'\n' {
            break;
        }
        if bytes.len() > 3 * 1024 * 1024 {
            return Err("IPC message exceeds 3 MiB limit".to_string());
        }
        bytes.push(ch[0]);
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|e| format!("Invalid UTF-8 IPC frame: {e}"))
}

pub fn write_line_to_pipe(handle: HANDLE, line: &str) -> Result<(), String> {
    let mut data = line.as_bytes().to_vec();
    data.push(b'\n');
    let mut offset = 0usize;
    while offset < data.len() {
        let mut written: u32 = 0;
        let ok = unsafe {
            WriteFile(
                handle,
                data[offset..].as_ptr(),
                (data.len() - offset) as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written == 0 {
            return Err("WriteFile to Named Pipe failed".to_string());
        }
        offset += written as usize;
    }
    Ok(())
}

/// Sends a single RPC request over Named Pipe and reads one JSON-line response.
/// Retries briefly on transient `ERROR_PIPE_BUSY` (231) and `ERROR_FILE_NOT_FOUND` (2)
/// so concurrent `GetLogs` / `StartTun` / `StopTun` calls never fail spuriously.
pub fn send_request(pipe_name: &str, req: &ServiceRequest) -> Result<ServiceResponse, String> {
    send_request_with_retry(pipe_name, req, Duration::from_millis(2_000))
}

/// Same as `send_request`, but lets callers specify the retry window for transient
/// `ERROR_FILE_NOT_FOUND` / `ERROR_PIPE_BUSY` errors (e.g., `Duration::ZERO` while polling
/// helper startup so early helper exits are detected immediately).
pub fn send_request_with_retry(
    pipe_name: &str,
    req: &ServiceRequest,
    retry_window: Duration,
) -> Result<ServiceResponse, String> {
    let wname = wide(pipe_name);
    let deadline = Instant::now() + retry_window;
    let mut file = loop {
        match OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(f) => break f,
            Err(e) => {
                let code = e.raw_os_error().map(|c| c as u32);
                if retry_window.is_zero() || Instant::now() >= deadline {
                    return Err(format!("Open pipe failed: {e}"));
                }
                match code {
                    Some(ERROR_PIPE_BUSY) => {
                        unsafe {
                            let _ = WaitNamedPipeW(wname.as_ptr(), 500);
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Some(ERROR_FILE_NOT_FOUND) => {
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    _ => return Err(format!("Open pipe failed: {e}")),
                }
            }
        }
    };
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    file.write_all(line.as_bytes())
        .map_err(|e| format!("Pipe write failed: {e}"))?;
    file.flush().ok();

    let mut reader = BufReader::new(file);
    let mut resp_line = String::new();
    reader
        .read_line(&mut resp_line)
        .map_err(|e| format!("Pipe read failed: {e}"))?;
    if resp_line.trim().is_empty() {
        return Err("Empty response from privileged helper/service".to_string());
    }
    serde_json::from_str(resp_line.trim()).map_err(|e| format!("Invalid IPC response: {e}"))
}
