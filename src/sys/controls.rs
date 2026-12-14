use std::mem::size_of;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::{
    BluetoothFindDeviceClose, BluetoothFindFirstDevice, BluetoothFindFirstRadio,
    BluetoothFindNextDevice, BluetoothFindRadioClose, BluetoothSetServiceState, BLUETOOTH_ADDRESS,
    BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS,
    BLUETOOTH_SERVICE_DISABLE, BLUETOOTH_SERVICE_ENABLE,
};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::NetworkManagement::WiFi::{
    dot11_BSS_type_any, wlan_connection_mode_profile, WlanCloseHandle, WlanConnect,
    WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle, WlanScan,
    WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE,
    WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, SW_SHOWNORMAL, WM_SETTINGCHANGE,
};
use windows::core::{w, BSTR, GUID, PCWSTR, VARIANT};

#[derive(Debug, Clone)]
pub struct WifiNetwork {
    pub ssid: String,
    pub profile_name: String,
    pub signal: u32,
    pub secured: bool,
    pub connected: bool,
    pub has_profile: bool,
}

#[derive(Debug, Clone)]
pub struct BluetoothDeviceItem {
    pub name: String,
    pub address: u64,
    pub connected: bool,
    pub paired: bool,
    pub class_of_device: u32,
}

#[derive(Debug, Clone)]
pub struct ControlsSnapshot {
    pub wifi_on: Option<bool>,
    pub bluetooth_on: Option<bool>,
    pub night_light_on: bool,
    pub dark_mode_on: bool,
    pub keep_awake_on: bool,
    pub brightness: Option<u8>,
}

impl Default for ControlsSnapshot {
    fn default() -> Self {
        Self {
            wifi_on: None,
            bluetooth_on: None,
            night_light_on: false,
            dark_mode_on: true,
            keep_awake_on: false,
            brightness: None,
        }
    }
}

pub fn read_controls_snapshot(keep_awake_on: bool) -> ControlsSnapshot {
    let (wifi_on, bluetooth_on) = read_radios();
    ControlsSnapshot {
        wifi_on,
        bluetooth_on,
        night_light_on: is_night_light_on(),
        dark_mode_on: is_dark_mode_on(),
        keep_awake_on,
        brightness: read_brightness(),
    }
}

fn read_radios() -> (Option<bool>, Option<bool>) {
    let Ok(op) = Radio::GetRadiosAsync() else {
        return (None, None);
    };
    let Ok(list) = op.get() else {
        return (None, None);
    };
    let mut wifi = None;
    let mut bt = None;
    if let Ok(count) = list.Size() {
        for i in 0..count {
            if let Ok(r) = list.GetAt(i) {
                let kind = r.Kind().ok();
                let on = r.State().ok().map(|s| s == RadioState::On);
                match kind {
                    Some(k) if k == RadioKind::WiFi => wifi = on,
                    Some(k) if k == RadioKind::Bluetooth => bt = on,
                    _ => {}
                }
            }
        }
    }
    (wifi, bt)
}

pub fn toggle_radio(kind: RadioKind) -> Option<bool> {
    let _ = Radio::RequestAccessAsync().and_then(|op| op.get());
    let list = Radio::GetRadiosAsync().ok()?.get().ok()?;
    let count = list.Size().ok()?;
    for i in 0..count {
        if let Ok(r) = list.GetAt(i) {
            if r.Kind().ok() == Some(kind) {
                let current = r.State().ok()? == RadioState::On;
                let next_state = if current {
                    RadioState::Off
                } else {
                    RadioState::On
                };
                if let Ok(op) = r.SetStateAsync(next_state) {
                    let _ = op.get();
                }
                return Some(!current);
            }
        }
    }
    None
}

pub fn scan_wifi_networks(trigger_rescan: bool) -> Vec<WifiNetwork> {
    unsafe {
        let mut neg_ver = 0u32;
        let mut handle = HANDLE::default();
        if WlanOpenHandle(2, None, &mut neg_ver, &mut handle) != 0 {
            return Vec::new();
        }

        let mut iface_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(handle, None, &mut iface_list_ptr) != 0 || iface_list_ptr.is_null() {
            let _ = WlanCloseHandle(handle, None);
            return Vec::new();
        }

        let num_ifaces = (*iface_list_ptr).dwNumberOfItems;
        let mut results: Vec<WifiNetwork> = Vec::new();

        if num_ifaces > 0 {
            let iface = &(*iface_list_ptr).InterfaceInfo[0];
            let guid = iface.InterfaceGuid;

            if trigger_rescan {
                let _ = WlanScan(handle, &guid, None, None, None);
            }

            let mut net_list_ptr = std::ptr::null_mut();
            if WlanGetAvailableNetworkList(handle, &guid, 0, None, &mut net_list_ptr) == 0
                && !net_list_ptr.is_null()
            {
                let count = (*net_list_ptr).dwNumberOfItems as usize;
                let slice: &[WLAN_AVAILABLE_NETWORK] =
                    std::slice::from_raw_parts((*net_list_ptr).Network.as_ptr(), count);

                for net in slice {
                    let ssid_len = (net.dot11Ssid.uSSIDLength as usize).min(32);
                    if ssid_len == 0 {
                        continue;
                    }
                    let ssid = String::from_utf8_lossy(&net.dot11Ssid.ucSSID[..ssid_len]).to_string();
                    if ssid.trim().is_empty() {
                        continue;
                    }

                    let end = net
                        .strProfileName
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(net.strProfileName.len());
                    let profile_name = String::from_utf16_lossy(&net.strProfileName[..end]);

                    let connected = (net.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED) != 0;
                    let has_profile = (net.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE) != 0
                        && !profile_name.is_empty();
                    let secured = net.bSecurityEnabled.as_bool();
                    let signal = net.wlanSignalQuality;

                    if let Some(existing) = results.iter_mut().find(|n| n.ssid == ssid) {
                        existing.connected |= connected;
                        existing.has_profile |= has_profile;
                        if existing.profile_name.is_empty() {
                            existing.profile_name = profile_name;
                        }
                        if signal > existing.signal {
                            existing.signal = signal;
                        }
                    } else {
                        results.push(WifiNetwork {
                            ssid,
                            profile_name,
                            signal,
                            secured,
                            connected,
                            has_profile,
                        });
                    }
                }
                WlanFreeMemory(net_list_ptr.cast());
            }
        }

        WlanFreeMemory(iface_list_ptr.cast());
        let _ = WlanCloseHandle(handle, None);

        results.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then(b.has_profile.cmp(&a.has_profile))
                .then(b.signal.cmp(&a.signal))
        });
        results
    }
}

pub fn connect_wifi_network(profile_name: &str, has_profile: bool) {
    if !has_profile || profile_name.is_empty() {
        // Open native Windows available-networks flyout so new WPA2/WPA3 passwords stay secure
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                w!("ms-availablenetworks:"),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
        return;
    }

    unsafe {
        let mut neg_ver = 0u32;
        let mut handle = HANDLE::default();
        if WlanOpenHandle(2, None, &mut neg_ver, &mut handle) != 0 {
            return;
        }
        let mut iface_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(handle, None, &mut iface_list_ptr) == 0 && !iface_list_ptr.is_null() {
            if (*iface_list_ptr).dwNumberOfItems > 0 {
                let guid = (*iface_list_ptr).InterfaceInfo[0].InterfaceGuid;
                let wide: Vec<u16> = profile_name.encode_utf16().chain(Some(0)).collect();
                let params = WLAN_CONNECTION_PARAMETERS {
                    wlanConnectionMode: wlan_connection_mode_profile,
                    strProfile: PCWSTR(wide.as_ptr()),
                    pDot11Ssid: std::ptr::null_mut(),
                    pDesiredBssidList: std::ptr::null_mut(),
                    dot11BssType: dot11_BSS_type_any,
                    dwFlags: 0,
                };
                let _ = WlanConnect(handle, &guid, &params, None);
            }
            WlanFreeMemory(iface_list_ptr.cast());
        }
        let _ = WlanCloseHandle(handle, None);
    }
}

pub fn scan_bluetooth_devices(issue_inquiry: bool) -> Vec<BluetoothDeviceItem> {
    unsafe {
        let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: true.into(),
            fReturnRemembered: true.into(),
            fReturnUnknown: issue_inquiry.into(),
            fReturnConnected: true.into(),
            fIssueInquiry: issue_inquiry.into(),
            cTimeoutMultiplier: if issue_inquiry { 2 } else { 0 },
            hRadio: HANDLE::default(),
        };

        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };

        let Ok(hfind) = BluetoothFindFirstDevice(&params, &mut info) else {
            return Vec::new();
        };

        let mut list = Vec::new();
        loop {
            let end = info
                .szName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szName.len());
            let name = String::from_utf16_lossy(&info.szName[..end]).trim().to_string();
            if !name.is_empty() {
                let addr = info.Address.Anonymous.ullLong;
                if !list.iter().any(|d: &BluetoothDeviceItem| d.address == addr) {
                    list.push(BluetoothDeviceItem {
                        name,
                        address: addr,
                        connected: info.fConnected.as_bool(),
                        paired: info.fAuthenticated.as_bool() || info.fRemembered.as_bool(),
                        class_of_device: info.ulClassofDevice,
                    });
                }
            }
            if BluetoothFindNextDevice(hfind, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(hfind);

        list.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then(b.paired.cmp(&a.paired))
                .then(a.name.cmp(&b.name))
        });
        list
    }
}

pub fn toggle_bluetooth_device(address: u64, paired: bool, currently_connected: bool) {
    if !paired {
        unsafe {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:bluetooth"),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
        return;
    }

    unsafe {
        let radio_params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio_handle = HANDLE::default();
        let Ok(rfind) = BluetoothFindFirstRadio(&radio_params, &mut radio_handle) else {
            return;
        };

        let mut info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            Address: BLUETOOTH_ADDRESS {
                Anonymous: windows::Win32::Devices::Bluetooth::BLUETOOTH_ADDRESS_0 {
                    ullLong: address,
                },
            },
            ..Default::default()
        };

        let flag = if currently_connected {
            BLUETOOTH_SERVICE_DISABLE
        } else {
            BLUETOOTH_SERVICE_ENABLE
        };

        // Standard Audio Sink (A2DP), Handsfree (HFP), Headset (HSP), and HID service GUIDs
        let services = [
            GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb),
            GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb),
            GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb),
            GUID::from_u128(0x00001124_0000_1000_8000_00805f9b34fb),
        ];

        let mut any_ok = false;
        for svc in &services {
            if BluetoothSetServiceState(radio_handle, &info, svc, flag) == 0 {
                any_ok = true;
            }
        }

        let _ = CloseHandle(radio_handle);
        let _ = BluetoothFindRadioClose(rfind);

        // If device uses a custom/LE-only profile, open Windows Bluetooth Quick Settings fallback
        if !any_ok && !currently_connected {
            let _ = ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:bluetooth"),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

pub fn is_dark_mode_on() -> bool {
    const SUBKEY: windows::core::PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, SUBKEY, 0, KEY_READ, &mut hkey).is_err() {
            return true;
        }
        let mut val: u32 = 0;
        let mut size: u32 = size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            None,
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            val == 0
        } else {
            true
        }
    }
}

pub fn toggle_dark_mode() -> bool {
    let next_dark = !is_dark_mode_on();
    let light_val: u32 = if next_dark { 0 } else { 1 };
    const SUBKEY: windows::core::PCWSTR =
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, SUBKEY, 0, KEY_WRITE, &mut hkey).is_ok() {
            let bytes = light_val.to_le_bytes();
            let _ = RegSetValueExW(hkey, w!("AppsUseLightTheme"), 0, REG_DWORD, Some(&bytes));
            let _ = RegSetValueExW(hkey, w!("SystemUsesLightTheme"), 0, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(hkey);

            let param = w!("ImmersiveColorSet");
            let mut _res = 0usize;
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(param.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                250,
                Some(&mut _res),
            );
        }
    }
    next_dark
}

const NL_SUBKEY: windows::core::PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate"
);

pub fn is_night_light_on() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, NL_SUBKEY, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut size: u32 = 0;
        let _ = RegQueryValueExW(hkey, w!("Data"), None, None, None, Some(&mut size));
        if size == 0 || size > 4096 {
            let _ = RegCloseKey(hkey);
            return false;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            hkey,
            w!("Data"),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && buf.len() > 18 && buf[18] == 0x15
    }
}

pub fn toggle_night_light() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            NL_SUBKEY,
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut size: u32 = 0;
        let _ = RegQueryValueExW(hkey, w!("Data"), None, None, None, Some(&mut size));
        if size < 24 || size > 4096 {
            let _ = RegCloseKey(hkey);
            return false;
        }
        let mut data = vec![0u8; size as usize];
        if RegQueryValueExW(
            hkey,
            w!("Data"),
            None,
            None,
            Some(data.as_mut_ptr()),
            Some(&mut size),
        )
        .is_err()
        {
            let _ = RegCloseKey(hkey);
            return false;
        }

        let currently_on = data.len() > 18 && data[18] == 0x15;
        let new_data = if currently_on {
            let mut out = vec![0u8; data.len().saturating_sub(2)];
            for i in 0..out.len() {
                out[i] = if i < 23 { data[i] } else { data[i + 2] };
            }
            if out.len() > 18 {
                out[18] = 0x13;
            }
            out
        } else {
            let mut out = vec![0u8; data.len() + 2];
            for i in 0..data.len() {
                if i < 23 {
                    out[i] = data[i];
                } else {
                    out[i + 2] = data[i];
                }
            }
            if out.len() > 24 {
                out[18] = 0x15;
                out[23] = 0x10;
                out[24] = 0x00;
            }
            out
        };

        let next_on = !currently_on;
        let _ = RegSetValueExW(hkey, w!("Data"), 0, REG_BINARY, Some(&new_data));
        let _ = RegCloseKey(hkey);
        next_on
    }
}

pub fn set_keep_awake(enable: bool) {
    unsafe {
        if enable {
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// Reads display brightness (0..=100) via laptop WMI, LCD IOCTL, or DDC/CI dxva2.
pub fn read_brightness() -> Option<u8> {
    read_wmi_brightness()
        .or_else(read_lcd_brightness)
        .or_else(read_ddc_brightness)
}

/// Sets display brightness (0..=100) via laptop WMI, LCD IOCTL, or DDC/CI dxva2.
pub fn set_brightness(percent: u8) {
    let pct = percent.min(100);
    if !set_wmi_brightness(pct) && !set_lcd_brightness(pct) {
        set_ddc_brightness(pct);
    }
}

unsafe fn wmi_connect() -> windows::core::Result<IWbemServices> {
    let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
    let services = locator.ConnectServer(
        &BSTR::from("root\\WMI"),
        &BSTR::new(),
        &BSTR::new(),
        &BSTR::new(),
        0,
        &BSTR::new(),
        None,
    )?;
    let _ = CoSetProxyBlanket(
        &services,
        10, // RPC_C_AUTHN_WINNT
        0,  // RPC_C_AUTHZ_NONE
        None,
        RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_IMP_LEVEL_IMPERSONATE,
        None,
        EOAC_NONE,
    );
    Ok(services)
}

fn read_wmi_brightness() -> Option<u8> {
    unsafe {
        let services = wmi_connect().ok()?;
        let enumerator = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;

        let mut objs = [None];
        let mut ret = 0u32;
        let hr = enumerator.Next(WBEM_INFINITE, &mut objs, &mut ret);
        if hr.is_err() || ret == 0 {
            return None;
        }
        let obj = objs[0].as_ref()?;
        let mut val = VARIANT::default();
        obj.Get(w!("CurrentBrightness"), 0, &mut val, None, None)
            .ok()?;
        let b: u8 = val.to_string().trim().parse::<u8>().ok()?;
        Some(b.min(100))
    }
}

fn set_wmi_brightness(percent: u8) -> bool {
    unsafe {
        let Ok(services) = wmi_connect() else {
            return false;
        };
        let Ok(enumerator) = services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT InstanceName FROM WmiMonitorBrightnessMethods"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        ) else {
            return false;
        };
        let mut objs = [None];
        let mut ret = 0u32;
        if enumerator.Next(WBEM_INFINITE, &mut objs, &mut ret).is_err() || ret == 0 {
            return false;
        }
        let Some(obj) = objs[0].as_ref() else {
            return false;
        };
        let mut path_var = VARIANT::default();
        if obj.Get(w!("__RELPATH"), 0, &mut path_var, None, None).is_err() {
            return false;
        }
        let rel_path = path_var.to_string();
        if rel_path.is_empty() {
            return false;
        }

        let mut class_obj: Option<IWbemClassObject> = None;
        if services
            .GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                Default::default(),
                None,
                Some(&mut class_obj),
                None,
            )
            .is_err()
        {
            return false;
        }
        let Some(class_obj) = class_obj else {
            return false;
        };
        let mut in_params_def: Option<IWbemClassObject> = None;
        if class_obj
            .GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut in_params_def,
                std::ptr::null_mut(),
            )
            .is_err()
        {
            return false;
        }
        let Some(in_params_def) = in_params_def else {
            return false;
        };
        let Ok(in_params) = in_params_def.SpawnInstance(0) else {
            return false;
        };

        // WMI Automation rejects VT_UI4 (u32) in Put; use VT_I4 (i32) for Timeout and VT_UI1 (u8) for Brightness.
        let timeout_var = VARIANT::from(0i32);
        let level_var = VARIANT::from(percent);
        if in_params.Put(w!("Timeout"), 0, &timeout_var, 0).is_err() {
            return false;
        }
        if in_params.Put(w!("Brightness"), 0, &level_var, 0).is_err() {
            let level_i32 = VARIANT::from(percent as i32);
            if in_params.Put(w!("Brightness"), 0, &level_i32, 0).is_err() {
                return false;
            }
        }

        services
            .ExecMethod(
                &BSTR::from(rel_path),
                &BSTR::from("WmiSetBrightness"),
                Default::default(),
                None,
                &in_params,
                None,
                None,
            )
            .is_ok()
    }
}

#[repr(C)]
struct DisplayBrightness {
    uc_display_policy: u8,
    uc_ac_brightness: u8,
    uc_dc_brightness: u8,
}

const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x00230498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023049C;

fn read_lcd_brightness() -> Option<u8> {
    unsafe {
        let h = CreateFileW(
            w!("\\\\.\\LCD"),
            0x80000000 | 0x40000000, // GENERIC_READ | GENERIC_WRITE
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()?;
        let mut db = DisplayBrightness {
            uc_display_policy: 0,
            uc_ac_brightness: 0,
            uc_dc_brightness: 0,
        };
        let mut bytes_ret = 0u32;
        let ok = DeviceIoControl(
            h,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some((&mut db as *mut DisplayBrightness).cast()),
            size_of::<DisplayBrightness>() as u32,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(h);
        if ok {
            Some(db.uc_ac_brightness.min(100))
        } else {
            None
        }
    }
}

fn set_lcd_brightness(percent: u8) -> bool {
    unsafe {
        let Ok(h) = CreateFileW(
            w!("\\\\.\\LCD"),
            0x80000000 | 0x40000000,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return false;
        };
        let mut db = DisplayBrightness {
            uc_display_policy: 3, // apply to both AC and DC
            uc_ac_brightness: percent.min(100),
            uc_dc_brightness: percent.min(100),
        };
        let mut bytes_ret = 0u32;
        let ok = DeviceIoControl(
            h,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            Some((&mut db as *mut DisplayBrightness).cast()),
            size_of::<DisplayBrightness>() as u32,
            None,
            0,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

fn read_ddc_brightness() -> Option<u8> {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).ok()?;
        if count == 0 {
            return None;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).ok()?;
        let mut min = 0u32;
        let mut cur = 0u32;
        let mut max = 0u32;
        let ok =
            GetMonitorBrightness(monitors[0].hPhysicalMonitor, &mut min, &mut cur, &mut max) != 0;
        let _ = DestroyPhysicalMonitors(&monitors);
        if ok && max > min {
            let pct = (((cur - min) as f32 / (max - min) as f32) * 100.0).round() as u8;
            Some(pct.min(100))
        } else {
            None
        }
    }
}

fn set_ddc_brightness(percent: u8) {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).is_err() {
            return;
        }
        let mut min = 0u32;
        let mut cur = 0u32;
        let mut max = 0u32;
        if GetMonitorBrightness(monitors[0].hPhysicalMonitor, &mut min, &mut cur, &mut max) != 0
            && max > min
        {
            let target = min + (((max - min) as f32 * (percent as f32 / 100.0)).round() as u32);
            let _ = SetMonitorBrightness(monitors[0].hPhysicalMonitor, target);
        }
        let _ = DestroyPhysicalMonitors(&monitors);
    }
}
