use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Console::{
    AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_BREAK_EVENT,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

const MAX_LOG_LINES: usize = 400;
static CONSOLE_CTRL_MUTEX: Mutex<()> = Mutex::new(());

struct JobHandle(HANDLE);
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

impl Drop for JobHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub struct XrayProcess {
    child: Child,
    _job: Option<JobHandle>,
    logs: Arc<Mutex<VecDeque<String>>>,
    started_at: Instant,
    pub api_port: u16,
}

impl XrayProcess {
    pub fn spawn(
        xray_exe: &Path,
        config_path: &Path,
        asset_dir: &Path,
        api_port: u16,
        shared_logs: Arc<Mutex<VecDeque<String>>>,
    ) -> Result<Self, String> {
        let mut cmd = Command::new(xray_exe);
        cmd.arg("run")
            .arg("-c")
            .arg(config_path)
            .env("XRAY_LOCATION_ASSET", asset_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // CREATE_NO_WINDOW gives xray.exe an invisible console so AttachConsole + CTRL_BREAK_EVENT works;
            // CREATE_NEW_PROCESS_GROUP makes pgid == pid so CTRL_BREAK_EVENT targets only this child.
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn xray.exe: {e}"))?;

        let job = create_kill_on_close_job(child.as_raw_handle() as HANDLE);

        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, shared_logs.clone(), "xray");
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, shared_logs.clone(), "xray/err");
        }

        Ok(Self {
            child,
            _job: job,
            logs: shared_logs,
            started_at: Instant::now(),
            api_port,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn logs_snapshot(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Graceful Windows shutdown sequence required so Xray-core's `defer server.Close()` executes
    /// `outboundGuard.restore()` (`WeakHostSend`), `FlushRoutes`, and `flushDNSCache()`.
    /// Falls back to `TerminateProcess` (and Job Object `KILL_ON_JOB_CLOSE`) only after `grace` expires.
    pub fn stop_graceful(&mut self, grace: Duration) {
        if !self.is_running() {
            return;
        }
        let pid = self.pid();
        let sent = send_ctrl_break_to_pid(pid);
        if sent {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline {
                if !self.is_running() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for XrayProcess {
    fn drop(&mut self) {
        self.stop_graceful(Duration::from_millis(2_500));
    }
}

fn create_kill_on_close_job(process_handle: HANDLE) -> Option<JobHandle> {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return None;
        }
        if AssignProcessToJobObject(job, process_handle) == 0 {
            CloseHandle(job);
            return None;
        }
        Some(JobHandle(job))
    }
}

fn send_ctrl_break_to_pid(pid: u32) -> bool {
    let _guard = match CONSOLE_CTRL_MUTEX.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    unsafe {
        let _ = FreeConsole();
        if AttachConsole(pid) == 0 {
            return false;
        }
        let _ = SetConsoleCtrlHandler(None, 1);
        let ok = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0;
        let _ = FreeConsole();
        let _ = SetConsoleCtrlHandler(None, 0);
        ok
    }
}

fn spawn_log_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    logs: Arc<Mutex<VecDeque<String>>>,
    prefix: &'static str,
) {
    std::thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            if let Ok(mut q) = logs.lock() {
                if q.len() >= MAX_LOG_LINES {
                    q.pop_front();
                }
                q.push_back(format!("[{prefix}] {line}"));
            }
        }
    });
}
