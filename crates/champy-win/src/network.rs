use champy_core::auto_switch::{is_virtual_name, NetworkAdapterInfo};
use std::collections::HashMap;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::NetworkManagement::WiFi::{
    wlan_interface_state_connected, wlan_intf_opcode_current_connection, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST,
};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

/// Enumerates physical and virtual Windows network adapters using IP Helper API + optional Wi-Fi SSIDs via WLAN API.
pub fn list_adapters() -> Vec<NetworkAdapterInfo> {
    let ssids = query_connected_wifi_ssids();
    unsafe {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS
            | GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size: u32 = 32 * 1024;
        let mut buf: Vec<u8> = vec![0; size as usize];
        let mut rc = GetAdaptersAddresses(
            AF_UNSPEC as u32,
            flags,
            std::ptr::null(),
            buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
            &mut size,
        );
        if rc == ERROR_BUFFER_OVERFLOW {
            buf.resize(size as usize, 0);
            rc = GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>(),
                &mut size,
            );
        }
        if rc != NO_ERROR {
            return Vec::new();
        }

        let mut out = Vec::new();
        let mut ptr = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !ptr.is_null() {
            let a = &*ptr;
            let alias = pwstr_to_string(a.FriendlyName);
            let description = pwstr_to_string(a.Description);
            let guid_str = format_guid(&a.AdapterName);
            let is_up = a.OperStatus == IfOperStatusUp;
            let has_default_gateway = !a.FirstGatewayAddress.is_null();
            let lower_desc = description.to_ascii_lowercase();
            let lower_alias = alias.to_ascii_lowercase();
            let is_virtual = a.IfType == 24
                || a.IfType == 131
                || is_virtual_name(&lower_desc)
                || is_virtual_name(&lower_alias);
            let ssid = if a.IfType == 71 && is_up {
                ssids.get(&guid_str.to_ascii_lowercase()).cloned()
            } else {
                None
            };
            out.push(NetworkAdapterInfo {
                luid: a.Luid.Value,
                alias,
                description,
                if_type: a.IfType,
                is_up,
                has_default_gateway,
                is_virtual_or_vpn: is_virtual,
                ssid,
            });
            ptr = a.Next;
        }
        out
    }
}

unsafe fn pwstr_to_string(ptr: *mut u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

unsafe fn format_guid(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
    }
}

fn query_connected_wifi_ssids() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let mut neg_version: u32 = 0;
        let mut client = std::ptr::null_mut();
        if WlanOpenHandle(2, std::ptr::null(), &mut neg_version, &mut client) != 0 {
            return map;
        }
        let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(client, std::ptr::null(), &mut list_ptr) == 0 && !list_ptr.is_null() {
            let count = (*list_ptr).dwNumberOfItems as usize;
            let items = std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count);
            for iface in items {
                if iface.isState != wlan_interface_state_connected {
                    continue;
                }
                let mut data_size: u32 = 0;
                let mut data_ptr: *mut c_void = std::ptr::null_mut();
                let mut opcode_val_type = 0;
                if WlanQueryInterface(
                    client,
                    &iface.InterfaceGuid,
                    wlan_intf_opcode_current_connection,
                    std::ptr::null(),
                    &mut data_size,
                    &mut data_ptr,
                    &mut opcode_val_type,
                ) == 0
                    && !data_ptr.is_null()
                    && (data_size as usize) >= std::mem::size_of::<WLAN_CONNECTION_ATTRIBUTES>()
                {
                    let attrs = &*(data_ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>());
                    let ssid_struct = &attrs.wlanAssociationAttributes.dot11Ssid;
                    let len = (ssid_struct.uSSIDLength as usize).min(ssid_struct.ucSSID.len());
                    if len > 0 {
                        let ssid = String::from_utf8_lossy(&ssid_struct.ucSSID[..len]).into_owned();
                        let g = iface.InterfaceGuid;
                        let guid_key = format!(
                            "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
                            g.data1, g.data2, g.data3,
                            g.data4[0], g.data4[1], g.data4[2], g.data4[3],
                            g.data4[4], g.data4[5], g.data4[6], g.data4[7],
                        );
                        map.insert(guid_key, ssid);
                    }
                    WlanFreeMemory(data_ptr);
                }
            }
            WlanFreeMemory(list_ptr.cast());
        }
        WlanCloseHandle(client, std::ptr::null());
    }
    map
}
