#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use champy_core::auto_switch::classify_adapter;
use champy_core::ipc::{
    validate_tun_config_json, ServiceRequest, ServiceResponse, DEFAULT_SERVICE_NAME,
    DEFAULT_SERVICE_PIPE,
};
use champy_core::model::RecoveryState;
use champy_core::storage::{read_json_or_default, write_atomic_json};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
use champy_win::{
    hash::verify_runtime_assets,
    network::list_adapters,
    pipe::{create_secure_pipe, current_user_sid, read_line_from_pipe, write_line_to_pipe},
    process::XrayProcess,
    recovery::{restore_weak_host_send, snapshot_weak_host_send},
    wfp_killswitch::KillSwitchGuard,
};

#[cfg(windows)]
use windows_service::{
    define_windows_service,
    service::{
        ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, WAIT_OBJECT_0,
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::FlushFileBuffers;
#[cfg(windows)]
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, DisconnectNamedPipe};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_SYNCHRONIZE,
};

#[cfg(windows)]
define_windows_service!(ffi_service_main, service_main);

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    {
        if args.iter().any(|a| a == "--service") {
            let _ = service_dispatcher::start(DEFAULT_SERVICE_NAME, ffi_service_main);
            return;
        }
        if args.iter().any(|a| a == "--install") {
            let user_sid = arg_value(&args, "--user-sid").or_else(|| current_user_sid().ok());
            if let Err(e) = install_service(user_sid.as_deref()) {
                eprintln!("install_service failed: {e}");
                std::process::exit(1);
            }
            return;
        }
        if args.iter().any(|a| a == "--uninstall") {
            if let Err(e) = uninstall_service() {
                eprintln!("uninstall_service failed: {e}");
                std::process::exit(1);
            }
            return;
        }
        if args.iter().any(|a| a == "--helper") {
            let pipe_name =
                arg_value(&args, "--pipe").unwrap_or_else(|| DEFAULT_SERVICE_PIPE.to_string());
            let user_sid = arg_value(&args, "--user-sid");
            let client_pid = arg_value(&args, "--client-pid").and_then(|s| s.parse::<u32>().ok());
            run_server_loop(&pipe_name, user_sid.as_deref(), client_pid, None);
            return;
        }
    }
    let _ = args;
    eprintln!("Usage: champy-service --service | --install [--user-sid SID] | --uninstall | --helper [--pipe NAME] [--user-sid SID] [--client-pid PID]");
}

#[cfg(windows)]
fn arg_value(args: &[String], flag: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1).cloned()
}

#[cfg(windows)]
fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(windows)]
fn service_data_dir() -> PathBuf {
    let base = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    PathBuf::from(base).join("champy_pc")
}

/// Appends diagnostic helper/service events (strictly without URLs, HWIDs, tokens, or config JSON).
#[cfg(windows)]
fn helper_log(msg: &str) {
    use std::io::Write;
    let dir = service_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let log_path = dir.join("helper.log");
    if std::fs::metadata(&log_path).is_ok_and(|m| m.len() > 1024 * 1024) {
        let _ = std::fs::remove_file(&log_path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        let ts = champy_core::link_utils::now_millis();
        let _ = writeln!(f, "[{ts}] {msg}");
    }
}

#[cfg(windows)]
fn install_service(allowed_user_sid: Option<&str>) -> Result<(), String> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| format!("Open SCM: {e}"))?;

    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    // Persist allowed user SID inside ProgramData ACL-protected dir so LocalSystem service knows who can connect.
    if let Some(sid) = allowed_user_sid {
        let dir = service_data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("allowed-sid.txt"), sid.trim());
    }

    let info = ServiceInfo {
        name: OsString::from(DEFAULT_SERVICE_NAME),
        display_name: OsString::from("Champy PC VPN Service"),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe,
        launch_arguments: vec![OsString::from("--service")],
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };

    let service = match manager.create_service(&info, ServiceAccess::ALL_ACCESS) {
        Ok(s) => s,
        Err(_) => {
            let s = manager
                .open_service(DEFAULT_SERVICE_NAME, ServiceAccess::ALL_ACCESS)
                .map_err(|e| format!("open existing service: {e}"))?;
            s.change_config(&info)
                .map_err(|e| format!("update service config: {e}"))?;
            s
        }
    };
    let _ = service.set_description("Privileged TUN helper for champy_pc (Xray-core + Wintun).");
    let _ = service.start(&[] as &[&str]);
    Ok(())
}

#[cfg(windows)]
fn uninstall_service() -> Result<(), String> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("Open SCM: {e}"))?;
    let service = manager
        .open_service(
            DEFAULT_SERVICE_NAME,
            ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS,
        )
        .map_err(|e| format!("open service: {e}"))?;
    let _ = service.stop();
    std::thread::sleep(Duration::from_millis(400));
    service.delete().map_err(|e| format!("delete service: {e}"))?;
    Ok(())
}

#[cfg(windows)]
fn service_main(_arguments: Vec<OsString>) {
    let stop_flag = Arc::new(Mutex::new(false));
    let stop_cb = stop_flag.clone();
    let event_handler = move |control_event| -> ServiceControlHandlerResult {
        match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                if let Ok(mut f) = stop_cb.lock() {
                    *f = true;
                }
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        }
    };

    let Ok(status_handle) = service_control_handler::register(DEFAULT_SERVICE_NAME, event_handler)
    else {
        return;
    };

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    });

    let allowed_sid = std::fs::read_to_string(service_data_dir().join("allowed-sid.txt"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| s.starts_with("S-1-"));

    run_server_loop(
        DEFAULT_SERVICE_PIPE,
        allowed_sid.as_deref(),
        None,
        Some(stop_flag),
    );

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    });
}

#[cfg(windows)]
struct TunState {
    xray: Option<XrayProcess>,
    kill_switch: Option<KillSwitchGuard>,
    logs: Arc<Mutex<VecDeque<String>>>,
    recovery_path: PathBuf,
    runtime_config_path: PathBuf,
    asset_dir: PathBuf,
}

#[cfg(windows)]
impl TunState {
    fn new() -> Self {
        let data_dir = service_data_dir();
        let _ = std::fs::create_dir_all(&data_dir);
        let asset_dir = exe_dir();
        let recovery_path = data_dir.join("service-recovery.json");
        let runtime_config_path = data_dir.join("service-xray.json");
        let state = Self {
            xray: None,
            kill_switch: None,
            logs: Arc::new(Mutex::new(VecDeque::new())),
            recovery_path,
            runtime_config_path,
            asset_dir,
        };
        state.recover_if_dirty();
        state
    }

    fn recover_if_dirty(&self) {
        let mut rec: RecoveryState = read_json_or_default(&self.recovery_path);
        if rec.dirty_tun && !rec.weak_host_send_backups.is_empty() {
            let warnings = restore_weak_host_send(&rec.weak_host_send_backups);
            if let Ok(mut q) = self.logs.lock() {
                q.push_back(format!(
                    "[service] Recovered WeakHostSend for {} entries (warnings={})",
                    rec.weak_host_send_backups.len(),
                    warnings.len()
                ));
                for w in warnings {
                    q.push_back(format!("[service/warn] {w}"));
                }
            }
            rec.dirty_tun = false;
            rec.weak_host_send_backups.clear();
            rec.active_pid = None;
            let _ = write_atomic_json(&self.recovery_path, &rec);
        }
    }

    fn start_tun(
        &mut self,
        config_json: &str,
        api_port: u16,
        kill_switch_enabled: bool,
        bypass_lan: bool,
        server_endpoints: &[String],
    ) -> ServiceResponse {
        // Strict privilege boundary validation before spawning xray.exe
        if let Err(e) = validate_tun_config_json(config_json, api_port, &self.asset_dir) {
            helper_log(&format!("start_tun rejected config: {e}"));
            return ServiceResponse::Error {
                message: format!("Config rejected: {e}"),
            };
        }
        if let Err(e) = verify_runtime_assets(&self.asset_dir) {
            helper_log(&format!("start_tun asset verification failed: {e}"));
            return ServiceResponse::Error {
                message: format!("Asset integrity check failed: {e}"),
            };
        }
        let xray_exe = self.asset_dir.join("xray.exe");
        let wintun_dll = self.asset_dir.join("wintun.dll");
        if !xray_exe.exists() {
            let msg = format!("xray.exe not found in {}", self.asset_dir.display());
            helper_log(&msg);
            return ServiceResponse::Error { message: msg };
        }
        if !wintun_dll.exists() {
            let msg = format!("wintun.dll not found in {}", self.asset_dir.display());
            helper_log(&msg);
            return ServiceResponse::Error { message: msg };
        }

        self.stop_tun();

        // Snapshot original WeakHostSend (v4/v6) for active physical adapters BEFORE Xray touches them.
        let physical_luids: Vec<(u64, String)> = list_adapters()
            .into_iter()
            .filter(|a| classify_adapter(a).is_some())
            .map(|a| (a.luid, a.alias))
            .collect();
        let backups = snapshot_weak_host_send(&physical_luids);
        let rec = RecoveryState {
            dirty_tun: true,
            weak_host_send_backups: backups,
            updated_at_ms: champy_core::link_utils::now_millis(),
            ..RecoveryState::default()
        };
        if let Err(e) = write_atomic_json(&self.recovery_path, &rec) {
            helper_log(&format!("start_tun failed to persist recovery state: {e}"));
            return ServiceResponse::Error {
                message: format!("Failed to persist recovery state: {e}"),
            };
        }
        if let Err(e) = std::fs::write(&self.runtime_config_path, config_json) {
            helper_log(&format!("start_tun failed to write runtime config: {e}"));
            return ServiceResponse::Error {
                message: format!("Failed to write runtime config: {e}"),
            };
        }

        match XrayProcess::spawn(
            &xray_exe,
            &self.runtime_config_path,
            &self.asset_dir,
            api_port,
            self.logs.clone(),
        ) {
            Ok(proc) => {
                let pid = proc.pid();
                let mut rec2 = rec;
                rec2.active_pid = Some(pid);
                let _ = write_atomic_json(&self.recovery_path, &rec2);
                self.xray = Some(proc);
                if kill_switch_enabled {
                    match KillSwitchGuard::enable(&xray_exe, bypass_lan, server_endpoints) {
                        Ok(guard) => {
                            self.kill_switch = Some(guard);
                            helper_log("WFP Kill Switch enabled");
                        }
                        Err(e) => {
                            helper_log(&format!("WFP Kill Switch error: {e}"));
                        }
                    }
                } else {
                    self.disable_kill_switch();
                }
                helper_log(&format!("start_tun ok (xray pid={pid}, api_port={api_port}, ks={})", self.kill_switch.is_some()));
                ServiceResponse::Ok {
                    message: format!("TUN started (pid={pid})"),
                }
            }
            Err(e) => {
                helper_log(&format!("start_tun xray spawn error: {e}"));
                self.disable_kill_switch();
                self.recover_if_dirty();
                ServiceResponse::Error { message: e }
            }
        }
    }

    fn disable_kill_switch(&mut self) {
        if let Some(mut ks) = self.kill_switch.take() {
            ks.disable();
            helper_log("WFP Kill Switch disabled");
        }
    }

    fn stop_xray_only(&mut self) {
        if let Some(mut proc) = self.xray.take() {
            helper_log(&format!("stop_xray_only (xray pid={})", proc.pid()));
            proc.stop_graceful(Duration::from_millis(3_000));
        }
        let _ = std::fs::remove_file(&self.runtime_config_path);
        self.recover_if_dirty();
    }

    fn stop_tun(&mut self) {
        self.stop_xray_only();
        self.disable_kill_switch();
    }

    fn handle_xray_api(&self, args: &[String]) -> ServiceResponse {
        let Some(_xray) = &self.xray else {
            return ServiceResponse::Error {
                message: "TUN is not running".to_string(),
            };
        };
        let xray_exe = self.asset_dir.join("xray.exe");
        let mut cmd = std::process::Command::new(xray_exe);
        use std::os::windows::process::CommandExt;
        cmd.arg("api")
            .args(args)
            .env("XRAY_LOCATION_ASSET", &self.asset_dir)
            .creation_flags(CREATE_NO_WINDOW);
        match cmd.output() {
            Ok(out) if out.status.success() => ServiceResponse::Ok {
                message: String::from_utf8_lossy(&out.stdout).into_owned(),
            },
            Ok(out) => ServiceResponse::Error {
                message: format!(
                    "xray api failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            },
            Err(e) => ServiceResponse::Error {
                message: format!("xray api spawn error: {e}"),
            },
        }
    }

    fn handle_request(&mut self, req: ServiceRequest) -> (ServiceResponse, bool) {
        match req {
            ServiceRequest::Ping => (
                ServiceResponse::Ok {
                    message: "pong".to_string(),
                },
                false,
            ),
            ServiceRequest::GetStatus => {
                let (running, pid, api_port, uptime_secs) = match self.xray.as_mut() {
                    Some(p) => {
                        if p.is_running() {
                            (true, Some(p.pid()), Some(p.api_port), p.uptime_secs())
                        } else {
                            // Keep Kill Switch armed if xray crashed unexpectedly!
                            self.stop_xray_only();
                            (false, None, None, 0)
                        }
                    }
                    None => (false, None, None, 0),
                };
                (
                    ServiceResponse::Status {
                        running,
                        pid,
                        api_port,
                        uptime_secs,
                        kill_switch_active: self.kill_switch.as_ref().is_some_and(|k| k.is_active()),
                    },
                    false,
                )
            }
            ServiceRequest::StartTun {
                config_json,
                api_port,
                kill_switch_enabled,
                bypass_lan,
                server_endpoints,
            } => (
                self.start_tun(
                    &config_json,
                    api_port,
                    kill_switch_enabled,
                    bypass_lan,
                    &server_endpoints,
                ),
                false,
            ),
            ServiceRequest::SetKillSwitch {
                enabled,
                bypass_lan,
                server_endpoints,
            } => {
                if enabled {
                    let xray_exe = self.asset_dir.join("xray.exe");
                    self.disable_kill_switch();
                    match KillSwitchGuard::enable(&xray_exe, bypass_lan, &server_endpoints) {
                        Ok(guard) => {
                            self.kill_switch = Some(guard);
                            helper_log("SetKillSwitch enabled");
                            (ServiceResponse::Ok { message: "Kill Switch enabled".to_string() }, false)
                        }
                        Err(e) => {
                            helper_log(&format!("SetKillSwitch failed: {e}"));
                            (ServiceResponse::Error { message: e }, false)
                        }
                    }
                } else {
                    self.disable_kill_switch();
                    (ServiceResponse::Ok { message: "Kill Switch disabled".to_string() }, false)
                }
            }
            ServiceRequest::StopTun => {
                self.stop_tun();
                (
                    ServiceResponse::Ok {
                        message: "TUN stopped".to_string(),
                    },
                    false,
                )
            }
            ServiceRequest::GetLogs => {
                let lines = self
                    .logs
                    .lock()
                    .map(|q| q.iter().cloned().collect())
                    .unwrap_or_default();
                (ServiceResponse::Logs { lines }, false)
            }
            ServiceRequest::AddOutbound {
                outbound_json,
                inbound_json,
                rule_json,
            } => {
                let Some(xray) = &self.xray else {
                    return (
                        ServiceResponse::Error {
                            message: "TUN not running".to_string(),
                        },
                        false,
                    );
                };
                let server = format!("--server=127.0.0.1:{}", xray.api_port);
                let tmp_dir = service_data_dir().join("probe-tmp");
                let _ = std::fs::create_dir_all(&tmp_dir);
                let id = uuid::Uuid::new_v4().simple().to_string();
                let ob_f = tmp_dir.join(format!("ob-{id}.json"));
                let ib_f = tmp_dir.join(format!("ib-{id}.json"));
                let rl_f = tmp_dir.join(format!("rl-{id}.json"));
                let _ = std::fs::write(&ob_f, outbound_json);
                let _ = std::fs::write(&ib_f, inbound_json);
                let _ = std::fs::write(&rl_f, rule_json);
                let r1 = self.handle_xray_api(&["ado".into(), server.clone(), ob_f.to_string_lossy().into_owned()]);
                let r2 = self.handle_xray_api(&["adi".into(), server.clone(), ib_f.to_string_lossy().into_owned()]);
                let r3 = self.handle_xray_api(&["adrules".into(), server, rl_f.to_string_lossy().into_owned()]);
                let _ = std::fs::remove_file(&ob_f);
                let _ = std::fs::remove_file(&ib_f);
                let _ = std::fs::remove_file(&rl_f);
                for r in [r1, r2, r3] {
                    if let ServiceResponse::Error { message } = r {
                        return (ServiceResponse::Error { message }, false);
                    }
                }
                (
                    ServiceResponse::Ok {
                        message: "probe added".to_string(),
                    },
                    false,
                )
            }
            ServiceRequest::RemoveProbeTag {
                inbound_tag,
                outbound_tag,
            } => {
                let Some(xray) = &self.xray else {
                    return (
                        ServiceResponse::Ok {
                            message: "not running".to_string(),
                        },
                        false,
                    );
                };
                if !inbound_tag.starts_with("probe-") || !outbound_tag.starts_with("probe-") {
                    return (
                        ServiceResponse::Error {
                            message: "Refused to remove non-probe tag".to_string(),
                        },
                        false,
                    );
                }
                let server = format!("--server=127.0.0.1:{}", xray.api_port);
                let _ = self.handle_xray_api(&["rmi".into(), server.clone(), inbound_tag]);
                let _ = self.handle_xray_api(&["rmo".into(), server.clone(), outbound_tag.clone()]);
                let _ = self.handle_xray_api(&["rmrules".into(), server, format!("rule-{outbound_tag}")]);
                (
                    ServiceResponse::Ok {
                        message: "probe removed".to_string(),
                    },
                    false,
                )
            }
            ServiceRequest::Shutdown => {
                self.stop_tun();
                (
                    ServiceResponse::Ok {
                        message: "shutting down".to_string(),
                    },
                    true,
                )
            }
        }
    }
}

#[cfg(windows)]
fn run_server_loop(
    pipe_name: &str,
    allowed_user_sid: Option<&str>,
    watch_client_pid: Option<u32>,
    stop_flag: Option<Arc<Mutex<bool>>>,
) {
    let state = Arc::new(Mutex::new(TunState::new()));
    helper_log(&format!(
        "server starting pipe={pipe_name} has_sid={} watch_pid={:?} asset_dir={}",
        allowed_user_sid.is_some_and(|s| !s.trim().is_empty()),
        watch_client_pid,
        exe_dir().display()
    ));

    // Watchdog for C3 on-demand helper: if the UI process exits/crashes, gracefully stop Xray & restore WeakHostSend.
    if let Some(pid) = watch_client_pid {
        let state_w = state.clone();
        std::thread::spawn(move || unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                if WaitForSingleObject(h, u32::MAX) == WAIT_OBJECT_0 {
                    helper_log("parent UI process exited; stopping TUN cleanly");
                    if let Ok(mut st) = state_w.lock() {
                        st.stop_tun();
                    }
                    std::process::exit(0);
                }
                CloseHandle(h);
            }
        });
    }

    // Keep ONE Named Pipe handle open across requests (DisconnectNamedPipe + ConnectNamedPipe)
    // so the pipe never disappears from `\\.\pipe\...` between `Ping` and `StartTun`.
    let pipe = loop {
        if stop_flag
            .as_ref()
            .is_some_and(|f| f.lock().is_ok_and(|g| *g))
        {
            return;
        }
        match create_secure_pipe(pipe_name, allowed_user_sid) {
            Ok(h) => {
                helper_log(&format!("pipe created ok: {pipe_name}"));
                break h;
            }
            Err(e) => {
                helper_log(&format!("create_secure_pipe error: {e}"));
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    };

    loop {
        if stop_flag
            .as_ref()
            .is_some_and(|f| f.lock().is_ok_and(|g| *g))
        {
            break;
        }
        let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) };
        if connected == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_CONNECTED {
                helper_log(&format!("ConnectNamedPipe error={err}"));
                std::thread::sleep(Duration::from_millis(25));
                continue;
            }
        }
        let mut should_exit = false;
        match read_line_from_pipe(pipe) {
            Ok(Some(line)) => {
                let resp = match serde_json::from_str::<ServiceRequest>(&line) {
                    Ok(req) => {
                        let mut st = match state.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        let (r, exit_now) = st.handle_request(req);
                        should_exit = exit_now;
                        r
                    }
                    Err(e) => ServiceResponse::Error {
                        message: format!("Invalid request: {e}"),
                    },
                };
                if let Ok(json) = serde_json::to_string(&resp) {
                    if let Err(e) = write_line_to_pipe(pipe, &json) {
                        helper_log(&format!("write_line_to_pipe error: {e}"));
                    }
                    unsafe {
                        let _ = FlushFileBuffers(pipe);
                    }
                }
            }
            Ok(None) => {}
            Err(e) => {
                helper_log(&format!("read_line_from_pipe error: {e}"));
            }
        }
        unsafe {
            DisconnectNamedPipe(pipe);
        }
        if should_exit {
            helper_log("server shutting down on Shutdown RPC");
            break;
        }
    }
    unsafe {
        CloseHandle(pipe);
    }
    if let Ok(mut st) = state.lock() {
        st.stop_tun();
    }
    helper_log("server exited cleanly");
}
