use champy_core::model::SavedWeakHostSend;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetIpInterfaceEntry, SetIpInterfaceEntry, MIB_IPINTERFACE_ROW,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Checks Windows registry `Tcpip6\Parameters\DisabledComponents` bit `0x10` (matches Xray `ipv6Off()`).
pub fn is_ipv6_disabled_in_registry() -> bool {
    unsafe {
        let path = wide(r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters");
        let mut hkey = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let name = wide("DisabledComponents");
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            (&mut val as *mut u32).cast::<u8>(),
            &mut len,
        );
        RegCloseKey(hkey);
        rc == 0 && kind == REG_DWORD && (val & 0x10) != 0
    }
}

/// Snapshots original `WeakHostSend` state (IPv4 & IPv6) for physical adapters BEFORE Xray TUN starts,
/// so crash recovery restores the exact original value instead of blindly forcing `true`.
pub fn snapshot_weak_host_send(luids: &[(u64, String)]) -> Vec<SavedWeakHostSend> {
    let mut out = Vec::new();
    for (luid, alias) in luids {
        for family in [AF_INET, AF_INET6] {
            if let Some(row) = get_ip_interface_row(*luid, family) {
                out.push(SavedWeakHostSend {
                    interface_luid: *luid,
                    interface_alias: alias.clone(),
                    family,
                    original_weak_host_send: row.WeakHostSend,
                });
            }
        }
    }
    out
}

/// Restores saved `WeakHostSend` entries via `SetIpInterfaceEntry`. Requires administrator/SYSTEM privileges.
pub fn restore_weak_host_send(backups: &[SavedWeakHostSend]) -> Vec<String> {
    let mut warnings = Vec::new();
    for entry in backups {
        let Some(mut row) = get_ip_interface_row(entry.interface_luid, entry.family) else {
            continue;
        };
        if row.WeakHostSend == entry.original_weak_host_send {
            continue;
        }
        row.WeakHostSend = entry.original_weak_host_send;
        if entry.family == AF_INET {
            // SetIpInterfaceEntry requires SitePrefixLength = 0 for IPv4 (matches Xray's setWeakHostSend).
            row.SitePrefixLength = 0;
        }
        let rc = unsafe { SetIpInterfaceEntry(&mut row) };
        if rc != 0 {
            warnings.push(format!(
                "SetIpInterfaceEntry({}, family={}) returned {rc}",
                entry.interface_alias, entry.family
            ));
        }
    }
    warnings
}

fn get_ip_interface_row(luid_value: u64, family: u16) -> Option<MIB_IPINTERFACE_ROW> {
    unsafe {
        let mut row: MIB_IPINTERFACE_ROW = std::mem::zeroed();
        row.Family = family;
        row.InterfaceLuid.Value = luid_value;
        let rc = GetIpInterfaceEntry(&mut row);
        if rc == 0 {
            Some(row)
        } else {
            None
        }
    }
}
