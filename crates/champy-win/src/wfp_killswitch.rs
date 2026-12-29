use std::ffi::OsStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Rpc::RPC_C_AUTHN_DEFAULT;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterAdd0, FwpmFreeMemory0,
    FwpmGetAppIdFromFileName0, FwpmSubLayerAdd0, FwpmSubLayerDeleteByKey0,
    FwpmTransactionAbort0, FwpmTransactionBegin0, FwpmTransactionCommit0, FWP_ACTION_BLOCK,
    FWP_ACTION_PERMIT, FWP_BYTE_BLOB, FWP_CONDITION_VALUE0, FWP_EMPTY, FWP_MATCH_EQUAL,
    FWP_UINT16, FWP_UINT8, FWP_V4_ADDR_MASK, FWP_V6_ADDR_MASK, FWPM_CONDITION_ALE_APP_ID,
    FWPM_CONDITION_IP_PROTOCOL, FWPM_CONDITION_IP_REMOTE_ADDRESS, FWPM_CONDITION_IP_REMOTE_PORT,
    FWPM_FILTER0, FWPM_FILTER_CONDITION0, FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_SESSION0, FWPM_SESSION_FLAG_DYNAMIC, FWPM_SUBLAYER0,
    FWP_V4_ADDR_AND_MASK, FWP_V6_ADDR_AND_MASK,
};

const KS_SUBLAYER_GUID: GUID = GUID {
    data1: 0xC4A3_7711,
    data2: 0x42F8,
    data3: 0x4E1B,
    data4: [0x9D, 0x22, 0x11, 0x5A, 0xE7, 0x0C, 0x9F, 0x02],
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Resolves endpoint hostnames/IP literals into concrete `IpAddr` entries for WFP allowlisting.
pub fn resolve_endpoints(endpoints: &[String]) -> Vec<IpAddr> {
    let mut out = Vec::new();
    for raw in endpoints {
        let t = raw.trim().trim_start_matches('[').trim_end_matches(']');
        if t.is_empty() {
            continue;
        }
        if let Ok(ip) = t.parse::<IpAddr>() {
            if !out.contains(&ip) {
                out.push(ip);
            }
            continue;
        }
        if let Ok(iter) = (t, 443u16).to_socket_addrs() {
            for sa in iter {
                let ip = sa.ip();
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

/// Owns a dynamic Windows Filtering Platform (WFP) session enforcing an outbound Kill Switch.
/// Because `FWPM_SESSION_FLAG_DYNAMIC` is used, Windows automatically removes every filter if
/// `champy-service.exe` crashes, AND `disable()`/`Drop` cleanly deletes the sublayer on normal stop.
pub struct KillSwitchGuard {
    engine: HANDLE,
}

unsafe impl Send for KillSwitchGuard {}
unsafe impl Sync for KillSwitchGuard {}

impl KillSwitchGuard {
    pub fn is_active(&self) -> bool {
        !self.engine.is_null()
    }

    pub fn enable(
        xray_exe: &Path,
        bypass_lan: bool,
        server_endpoints: &[String],
    ) -> Result<Self, String> {
        let mut session: FWPM_SESSION0 = unsafe { std::mem::zeroed() };
        let s_name = wide("champy_pc Kill Switch Session");
        session.displayData.name = s_name.as_ptr() as *mut u16;
        session.flags = FWPM_SESSION_FLAG_DYNAMIC;

        let mut engine: HANDLE = std::ptr::null_mut();
        let rc = unsafe {
            FwpmEngineOpen0(
                std::ptr::null(),
                RPC_C_AUTHN_DEFAULT as u32,
                std::ptr::null(),
                &session,
                &mut engine,
            )
        };
        if rc != 0 || engine.is_null() {
            return Err(format!("FwpmEngineOpen0 failed: 0x{rc:08X}"));
        }

        let res = unsafe { install_filters(engine, xray_exe, bypass_lan, server_endpoints) };
        if let Err(e) = res {
            unsafe {
                let _ = FwpmEngineClose0(engine);
            }
            return Err(e);
        }

        Ok(Self { engine })
    }

    pub fn disable(&mut self) {
        if self.engine.is_null() {
            return;
        }
        unsafe {
            let _ = FwpmSubLayerDeleteByKey0(self.engine, &KS_SUBLAYER_GUID);
            let _ = FwpmEngineClose0(self.engine);
        }
        self.engine = std::ptr::null_mut();
    }
}

impl Drop for KillSwitchGuard {
    fn drop(&mut self) {
        self.disable();
    }
}

unsafe fn install_filters(
    engine: HANDLE,
    xray_exe: &Path,
    bypass_lan: bool,
    server_endpoints: &[String],
) -> Result<(), String> {
    let rc = unsafe { FwpmTransactionBegin0(engine, 0) };
    if rc != 0 {
        return Err(format!("FwpmTransactionBegin0 failed: 0x{rc:08X}"));
    }

    let step = (|| -> Result<(), String> {
        unsafe {
            let mut sublayer: FWPM_SUBLAYER0 = std::mem::zeroed();
            let sl_name = wide("champy_pc Kill Switch");
            sublayer.subLayerKey = KS_SUBLAYER_GUID;
            sublayer.displayData.name = sl_name.as_ptr() as *mut u16;
            sublayer.weight = 0x7FFF;
            let rc = FwpmSubLayerAdd0(engine, &sublayer, std::ptr::null_mut());
            if rc != 0 {
                return Err(format!("FwpmSubLayerAdd0 failed: 0x{rc:08X}"));
            }

            // Weight 1: Block all outbound IPv4 & IPv6 by default.
            add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWP_ACTION_BLOCK, 1, &[], "ks_block_v4")?;
            add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWP_ACTION_BLOCK, 1, &[], "ks_block_v6")?;

            // Weight 10: Always allow loopback + Wintun subnet.
            permit_v4_cidr(engine, Ipv4Addr::new(127, 0, 0, 0), Ipv4Addr::new(255, 0, 0, 0), "ks_loopback_v4")?;
            permit_v6_cidr(engine, Ipv6Addr::LOCALHOST, 128, "ks_loopback_v6")?;
            permit_v4_cidr(engine, Ipv4Addr::new(10, 89, 0, 0), Ipv4Addr::new(255, 255, 255, 252), "ks_tun_v4")?;
            permit_v6_cidr(engine, Ipv6Addr::new(0xfc00, 0x0089, 0, 0, 0, 0, 0, 0), 64, "ks_tun_v6")?;

            // Weight 10: Allow DHCP (IPv4 UDP 67/68, IPv6 UDP 546/547).
            permit_udp_port(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V4, 67, "ks_dhcp4_67")?;
            permit_udp_port(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V4, 68, "ks_dhcp4_68")?;
            permit_udp_port(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V6, 546, "ks_dhcp6_546")?;
            permit_udp_port(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V6, 547, "ks_dhcp6_547")?;

            // Weight 10: Optional LAN bypass when bypass_lan == true.
            if bypass_lan {
                permit_v4_cidr(engine, Ipv4Addr::new(10, 0, 0, 0), Ipv4Addr::new(255, 0, 0, 0), "ks_lan_10")?;
                permit_v4_cidr(engine, Ipv4Addr::new(172, 16, 0, 0), Ipv4Addr::new(255, 240, 0, 0), "ks_lan_172")?;
                permit_v4_cidr(engine, Ipv4Addr::new(192, 168, 0, 0), Ipv4Addr::new(255, 255, 0, 0), "ks_lan_192")?;
                permit_v4_cidr(engine, Ipv4Addr::new(169, 254, 0, 0), Ipv4Addr::new(255, 255, 0, 0), "ks_lan_ll4")?;
                permit_v6_cidr(engine, Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10, "ks_lan_ll6")?;
                permit_v6_cidr(engine, Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7, "ks_lan_ula6")?;
            }

            // Weight 10: Allow xray.exe binary itself to reach the VPN server (and handle routed traffic).
            if xray_exe.exists() {
                let xray_w = wide(&xray_exe.to_string_lossy());
                let mut app_id: *mut FWP_BYTE_BLOB = std::ptr::null_mut();
                let rc = FwpmGetAppIdFromFileName0(xray_w.as_ptr(), &mut app_id);
                if rc == 0 && !app_id.is_null() {
                    let mut cond: FWPM_FILTER_CONDITION0 = std::mem::zeroed();
                    cond.fieldKey = FWPM_CONDITION_ALE_APP_ID;
                    cond.matchType = FWP_MATCH_EQUAL;
                    cond.conditionValue.r#type = windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::FWP_BYTE_BLOB_TYPE;
                    cond.conditionValue.Anonymous.byteBlob = app_id;
                    let _ = add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWP_ACTION_PERMIT, 10, &[cond], "ks_xray_v4");
                    let _ = add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWP_ACTION_PERMIT, 10, &[cond], "ks_xray_v6");
                    FwpmFreeMemory0((&mut app_id as *mut *mut FWP_BYTE_BLOB).cast());
                }
            }

            // Weight 10: Explicitly allow resolved active VPN server IPs.
            for ip in resolve_endpoints(server_endpoints) {
                match ip {
                    IpAddr::V4(v4) => {
                        let _ = permit_v4_cidr(engine, v4, Ipv4Addr::new(255, 255, 255, 255), "ks_srv_v4");
                    }
                    IpAddr::V6(v6) => {
                        let _ = permit_v6_cidr(engine, v6, 128, "ks_srv_v6");
                    }
                }
            }
        }

        Ok(())
    })();

    if let Err(e) = step {
        unsafe {
            let _ = FwpmTransactionAbort0(engine);
        }
        return Err(e);
    }

    let rc = unsafe { FwpmTransactionCommit0(engine) };
    if rc != 0 {
        unsafe {
            let _ = FwpmTransactionAbort0(engine);
        }
        return Err(format!("FwpmTransactionCommit0 failed: 0x{rc:08X}"));
    }
    Ok(())
}

unsafe fn add_filter(
    engine: HANDLE,
    layer: &GUID,
    action_type: u32,
    weight_u8: u8,
    conditions: &[FWPM_FILTER_CONDITION0],
    name: &str,
) -> Result<(), String> {
    let f_name = wide(name);
    let mut filter: FWPM_FILTER0 = unsafe { std::mem::zeroed() };
    filter.displayData.name = f_name.as_ptr() as *mut u16;
    filter.layerKey = *layer;
    filter.subLayerKey = KS_SUBLAYER_GUID;
    filter.weight.r#type = FWP_UINT8;
    filter.weight.Anonymous.uint8 = weight_u8;
    filter.action.r#type = action_type;
    if !conditions.is_empty() {
        filter.numFilterConditions = conditions.len() as u32;
        filter.filterCondition = conditions.as_ptr() as *mut FWPM_FILTER_CONDITION0;
    } else {
        filter.numFilterConditions = 0;
        filter.filterCondition = std::ptr::null_mut();
    }
    let mut id: u64 = 0;
    let rc = unsafe { FwpmFilterAdd0(engine, &filter, std::ptr::null_mut(), &mut id) };
    if rc != 0 {
        return Err(format!("FwpmFilterAdd0({name}) failed: 0x{rc:08X}"));
    }
    Ok(())
}

unsafe fn permit_v4_cidr(
    engine: HANDLE,
    addr: Ipv4Addr,
    mask: Ipv4Addr,
    name: &str,
) -> Result<(), String> {
    let mut am = FWP_V4_ADDR_AND_MASK {
        addr: u32::from_be_bytes(addr.octets()),
        mask: u32::from_be_bytes(mask.octets()),
    };
    let mut cond: FWPM_FILTER_CONDITION0 = unsafe { std::mem::zeroed() };
    cond.fieldKey = FWPM_CONDITION_IP_REMOTE_ADDRESS;
    cond.matchType = FWP_MATCH_EQUAL;
    cond.conditionValue.r#type = FWP_V4_ADDR_MASK;
    cond.conditionValue.Anonymous.v4AddrMask = &mut am;
    unsafe { add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWP_ACTION_PERMIT, 10, &[cond], name) }
}

unsafe fn permit_v6_cidr(
    engine: HANDLE,
    addr: Ipv6Addr,
    prefix_len: u8,
    name: &str,
) -> Result<(), String> {
    let mut am = FWP_V6_ADDR_AND_MASK {
        addr: addr.octets(),
        prefixLength: prefix_len,
    };
    let mut cond: FWPM_FILTER_CONDITION0 = unsafe { std::mem::zeroed() };
    cond.fieldKey = FWPM_CONDITION_IP_REMOTE_ADDRESS;
    cond.matchType = FWP_MATCH_EQUAL;
    cond.conditionValue.r#type = FWP_V6_ADDR_MASK;
    cond.conditionValue.Anonymous.v6AddrMask = &mut am;
    unsafe { add_filter(engine, &FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWP_ACTION_PERMIT, 10, &[cond], name) }
}

unsafe fn permit_udp_port(
    engine: HANDLE,
    layer: &GUID,
    port: u16,
    name: &str,
) -> Result<(), String> {
    let mut c_proto: FWPM_FILTER_CONDITION0 = unsafe { std::mem::zeroed() };
    c_proto.fieldKey = FWPM_CONDITION_IP_PROTOCOL;
    c_proto.matchType = FWP_MATCH_EQUAL;
    c_proto.conditionValue.r#type = FWP_UINT8;
    c_proto.conditionValue.Anonymous.uint8 = 17; // IPPROTO_UDP

    let mut c_port: FWPM_FILTER_CONDITION0 = unsafe { std::mem::zeroed() };
    c_port.fieldKey = FWPM_CONDITION_IP_REMOTE_PORT;
    c_port.matchType = FWP_MATCH_EQUAL;
    c_port.conditionValue.r#type = FWP_UINT16;
    c_port.conditionValue.Anonymous.uint16 = port;

    let _ = (FWP_EMPTY, FWP_CONDITION_VALUE0 { r#type: 0, Anonymous: unsafe { std::mem::zeroed() } });
    unsafe { add_filter(engine, layer, FWP_ACTION_PERMIT, 10, &[c_proto, c_port], name) }
}
