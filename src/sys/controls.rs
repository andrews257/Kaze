use std::mem::size_of;
use std::thread;
use std::time::{Duration, Instant};
use windows::Devices::Bluetooth::{BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::{DeviceInformationPairing, DevicePairingResultStatus};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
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
    WlanSetProfile, DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_80211_SHARED_KEY,
    DOT11_AUTH_ALGO_OWE, DOT11_AUTH_ALGO_RSNA, DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA,
    DOT11_AUTH_ALGO_WPA3_ENT, DOT11_AUTH_ALGO_WPA3_SAE, DOT11_AUTH_ALGO_WPA_PSK,
    DOT11_CIPHER_ALGO_CCMP, DOT11_CIPHER_ALGO_GCMP, DOT11_CIPHER_ALGO_TKIP,
    WLAN_AVAILABLE_NETWORK,
    WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_HAS_PROFILE,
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
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};
use windows::core::{w, BSTR, GUID, PCWSTR, VARIANT};

#[derive(Debug, Clone)]
pub struct WifiNetwork {
    pub ssid: String,
    pub profile_name: String,
    pub signal: u32,
    pub secured: bool,
    pub auth_algorithm: i32,
    pub cipher_algorithm: i32,
    pub connected: bool,
    pub has_profile: bool,
}

impl WifiNetwork {
    pub fn security_label(&self) -> &'static str {
        WifiSecurity::from_auth_algorithm(self.auth_algorithm).label()
    }

    pub fn security_requires_password(&self) -> bool {
        WifiSecurity::from_auth_algorithm(self.auth_algorithm).needs_password()
    }

    pub fn security_supported_by_kaze(&self) -> bool {
        WifiSecurity::from_auth_algorithm(self.auth_algorithm).supported_by_kaze()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WifiSecurity {
    Open,
    Wep,
    WpaPersonal,
    Wpa2Personal,
    Wpa3Personal,
    EnhancedOpen,
    Enterprise,
    Unknown,
}

impl WifiSecurity {
    pub fn from_auth_algorithm(auth: i32) -> Self {
        match auth {
            value if value == DOT11_AUTH_ALGO_80211_OPEN.0 => Self::Open,
            value if value == DOT11_AUTH_ALGO_80211_SHARED_KEY.0 => Self::Wep,
            value if value == DOT11_AUTH_ALGO_WPA_PSK.0 => Self::WpaPersonal,
            value if value == DOT11_AUTH_ALGO_RSNA_PSK.0 => Self::Wpa2Personal,
            value if value == DOT11_AUTH_ALGO_WPA3_SAE.0 => Self::Wpa3Personal,
            value if value == DOT11_AUTH_ALGO_OWE.0 => Self::EnhancedOpen,
            value
                if value == DOT11_AUTH_ALGO_WPA.0
                    || value == DOT11_AUTH_ALGO_RSNA.0
                    || value == DOT11_AUTH_ALGO_WPA3_ENT.0 =>
            {
                Self::Enterprise
            }
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Wep => "WEP (unsupported)",
            Self::WpaPersonal => "WPA Personal",
            Self::Wpa2Personal => "WPA2 Personal",
            Self::Wpa3Personal => "WPA3 Personal",
            Self::EnhancedOpen => "Enhanced Open",
            Self::Enterprise => "Enterprise",
            Self::Unknown => "Unknown security",
        }
    }

    pub fn needs_password(self) -> bool {
        matches!(
            self,
            Self::Wep | Self::WpaPersonal | Self::Wpa2Personal | Self::Wpa3Personal
        )
    }

    pub fn supported_by_kaze(self) -> bool {
        matches!(
            self,
            Self::Open
                | Self::WpaPersonal
                | Self::Wpa2Personal
                | Self::Wpa3Personal
                | Self::EnhancedOpen
        )
    }

    fn priority(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Wep => 1,
            Self::WpaPersonal => 2,
            Self::Wpa2Personal => 3,
            Self::Wpa3Personal => 4,
            Self::EnhancedOpen => 3,
            Self::Enterprise => 5,
            Self::Unknown => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BluetoothDeviceItem {
    pub name: String,
    pub address: u64,
    pub connected: bool,
    pub paired: bool,
}

#[derive(Debug, Clone)]
pub struct ControlsSnapshot {
    pub wifi_on: Option<bool>,
    pub bluetooth_on: Option<bool>,
    pub night_light_on: bool,
    pub dark_mode_on: bool,
    pub keep_awake_on: bool,
    pub keep_screen_on: bool,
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
            keep_screen_on: false,
            brightness: None,
        }
    }
}

pub fn read_controls_snapshot(keep_awake_on: bool, keep_screen_on: bool) -> ControlsSnapshot {
    let (wifi_on, bluetooth_on) = read_radios();
    ControlsSnapshot {
        wifi_on,
        bluetooth_on,
        night_light_on: is_night_light_on(),
        dark_mode_on: is_dark_mode_on(),
        keep_awake_on,
        keep_screen_on,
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

pub fn toggle_radio(kind: RadioKind) -> Result<bool, String> {
    let label = if kind == RadioKind::WiFi {
        "Wi-Fi"
    } else {
        "Bluetooth"
    };
    if let Ok(op) = Radio::RequestAccessAsync() {
        if let Ok(access) = op.get() {
            if access != RadioAccessStatus::Allowed {
                return Err(format!(
                    "Windows denied access to toggle {label}."
                ));
            }
        }
    }
    let list = Radio::GetRadiosAsync()
        .and_then(|op| op.get())
        .map_err(|_| format!("Could not access {label} radio."))?;
    let count = list
        .Size()
        .map_err(|_| format!("Could not enumerate {label} radios."))?;
    for i in 0..count {
        if let Ok(r) = list.GetAt(i) {
            if r.Kind().ok() == Some(kind) {
                let current = r
                    .State()
                    .map_err(|_| format!("Could not read {label} state."))?
                    == RadioState::On;
                let next_state = if current {
                    RadioState::Off
                } else {
                    RadioState::On
                };
                let status = r
                    .SetStateAsync(next_state)
                    .and_then(|op| op.get())
                    .map_err(|_| format!("Could not toggle {label}."))?;
                if status != RadioAccessStatus::Allowed {
                    return Err(format!(
                        "Windows denied permission to toggle {label}."
                    ));
                }
                return Ok(!current);
            }
        }
    }
    Err(format!("No {label} radio found on this PC."))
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
                    let auth_algorithm = net.dot11DefaultAuthAlgorithm.0;
                    let cipher_algorithm = net.dot11DefaultCipherAlgorithm.0;
                    let signal = net.wlanSignalQuality;

                    if let Some(existing) = results.iter_mut().find(|n| n.ssid == ssid) {
                        existing.connected |= connected;
                        existing.has_profile |= has_profile;
                        if WifiSecurity::from_auth_algorithm(auth_algorithm).priority()
                            > WifiSecurity::from_auth_algorithm(existing.auth_algorithm).priority()
                        {
                            existing.auth_algorithm = auth_algorithm;
                            existing.cipher_algorithm = cipher_algorithm;
                        }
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
                            auth_algorithm,
                            cipher_algorithm,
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

pub fn connect_wifi_network(
    ssid: &str,
    profile_name: &str,
    has_profile: bool,
    auth_algorithm: i32,
    cipher_algorithm: i32,
    password: &str,
) -> Result<(), String> {
    if ssid.is_empty() {
        return Err("The selected Wi-Fi network has no SSID.".to_string());
    }
    unsafe {
        let mut neg_ver = 0u32;
        let mut handle = HANDLE::default();
        if WlanOpenHandle(2, None, &mut neg_ver, &mut handle) != 0 {
            return Err("Windows could not open the Wi-Fi service.".to_string());
        }
        let mut iface_list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let result = (|| {
            if WlanEnumInterfaces(handle, None, &mut iface_list_ptr) != 0
                || iface_list_ptr.is_null()
                || (*iface_list_ptr).dwNumberOfItems == 0
            {
                return Err("Windows did not find a Wi-Fi adapter.".to_string());
            }

            let guid = (*iface_list_ptr).InterfaceInfo[0].InterfaceGuid;
            let selected_profile = if has_profile && !profile_name.is_empty() {
                profile_name
            } else {
                let xml = build_wifi_profile_xml(
                    ssid,
                    auth_algorithm,
                    cipher_algorithm,
                    password,
                )?;
                let mut profile_xml: Vec<u16> = xml.encode_utf16().chain(Some(0)).collect();
                let mut reason = 0u32;
                let status = WlanSetProfile(
                    handle,
                    &guid,
                    0,
                    PCWSTR(profile_xml.as_ptr()),
                    PCWSTR::null(),
                    true,
                    None,
                    &mut reason,
                );
                profile_xml.fill(0);
                if status != 0 {
                    return Err(format!(
                        "Windows could not save the Wi-Fi profile (error {status}, reason {reason})."
                    ));
                }
                ssid
            };

            let wide: Vec<u16> = selected_profile.encode_utf16().chain(Some(0)).collect();
            let params = WLAN_CONNECTION_PARAMETERS {
                wlanConnectionMode: wlan_connection_mode_profile,
                strProfile: PCWSTR(wide.as_ptr()),
                pDot11Ssid: std::ptr::null_mut(),
                pDesiredBssidList: std::ptr::null_mut(),
                dot11BssType: dot11_BSS_type_any,
                dwFlags: 0,
            };
            let status = WlanConnect(handle, &guid, &params, None);
            if status != 0 {
                return Err(format!(
                    "Windows rejected the Wi-Fi connection request (error {status})."
                ));
            }
            Ok(())
        })();

        if !iface_list_ptr.is_null() {
            WlanFreeMemory(iface_list_ptr.cast());
        }
        let _ = WlanCloseHandle(handle, None);

        result?;
    }

    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        if scan_wifi_networks(false)
            .iter()
            .any(|network| network.ssid == ssid && network.connected)
        {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err("Windows did not confirm a Wi-Fi connection before the timeout.".to_string())
}

fn build_wifi_profile_xml(
    ssid: &str,
    auth_algorithm: i32,
    cipher_algorithm: i32,
    password: &str,
) -> Result<String, String> {
    let security = WifiSecurity::from_auth_algorithm(auth_algorithm);
    if !security.supported_by_kaze() {
        return Err(format!(
            "{} networks need a different authentication method.",
            security.label()
        ));
    }
    if ssid.chars().any(|ch| !is_xml_char(ch)) {
        return Err("This network name contains characters Windows cannot save in a profile.".into());
    }
    if password.chars().any(|ch| !is_xml_char(ch)) {
        return Err("The password contains characters Windows cannot save in a profile.".into());
    }

    let (authentication, encryption) = match security {
        WifiSecurity::Open => ("open", "none"),
        WifiSecurity::EnhancedOpen => ("OWE", "AES"),
        WifiSecurity::WpaPersonal => ("WPAPSK", wifi_encryption(cipher_algorithm)?),
        WifiSecurity::Wpa2Personal => ("WPA2PSK", wifi_encryption(cipher_algorithm)?),
        WifiSecurity::Wpa3Personal => ("WPA3SAE", "AES"),
        _ => return Err(format!("{} networks are not supported.", security.label())),
    };

    let mut shared_key = String::new();
    if security.needs_password() {
        let is_hex_key = password.len() == 64 && password.bytes().all(|byte| byte.is_ascii_hexdigit());
        let valid_passphrase = (8..=63).contains(&password.as_bytes().len());
        if !valid_passphrase && !(is_hex_key && security != WifiSecurity::Wpa3Personal) {
            return Err(
                "Enter a Wi-Fi password between 8 and 63 characters (or a 64-digit WPA key)."
                    .to_string(),
            );
        }
        let key_type = if is_hex_key { "networkKey" } else { "passPhrase" };
        shared_key = format!(
            "<sharedKey><keyType>{key_type}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            escape_xml(password)
        );
    }

    Ok(format!(
        "<WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{}</name><SSIDConfig><SSID><name>{}</name></SSID><nonBroadcast>false</nonBroadcast></SSIDConfig><connectionType>ESS</connectionType><connectionMode>manual</connectionMode><autoSwitch>false</autoSwitch><MSM><security><authEncryption><authentication>{authentication}</authentication><encryption>{encryption}</encryption><useOneX>false</useOneX></authEncryption>{shared_key}</security></MSM></WLANProfile>",
        escape_xml(ssid),
        escape_xml(ssid)
    ))
}

fn wifi_encryption(cipher_algorithm: i32) -> Result<&'static str, String> {
    if cipher_algorithm == DOT11_CIPHER_ALGO_CCMP.0 {
        Ok("AES")
    } else if cipher_algorithm == DOT11_CIPHER_ALGO_GCMP.0 {
        Ok("GCMP")
    } else if cipher_algorithm == DOT11_CIPHER_ALGO_TKIP.0 {
        Ok("TKIP")
    } else {
        Err("This Wi-Fi network uses an unsupported encryption method.".to_string())
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn is_xml_char(ch: char) -> bool {
    matches!(ch, '\u{9}' | '\u{A}' | '\u{D}')
        || ('\u{20}'..='\u{D7FF}').contains(&ch)
        || ('\u{E000}'..='\u{FFFD}').contains(&ch)
        || ('\u{10000}'..='\u{10FFFF}').contains(&ch)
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

pub fn pair_bluetooth_device(address: u64) -> Result<(), String> {
    let pairing = pairing_for_address(address)?;
    if pairing
        .IsPaired()
        .map_err(|error| format!("Windows could not read pairing state: {error}"))?
    {
        return Ok(());
    }
    if !pairing
        .CanPair()
        .map_err(|error| format!("Windows could not check pairing support: {error}"))?
    {
        return Err("Windows can't pair this device from Kaze. Use Bluetooth Settings instead.".into());
    }

    let result = pairing
        .PairAsync()
        .map_err(|error| format!("Windows could not start pairing: {error}"))?
        .get()
        .map_err(|error| format!("Bluetooth pairing did not complete: {error}"))?;
    let status = result
        .Status()
        .map_err(|error| format!("Windows could not read the pairing result: {error}"))?;
    match status {
        DevicePairingResultStatus::Paired | DevicePairingResultStatus::AlreadyPaired => Ok(()),
        DevicePairingResultStatus::AuthenticationTimeout => {
            Err("Pairing timed out. Make sure the device is discoverable and try again.".into())
        }
        DevicePairingResultStatus::PairingCanceled => Err("Pairing was canceled.".into()),
        DevicePairingResultStatus::AuthenticationFailure
        | DevicePairingResultStatus::ConnectionRejected => {
            Err("The device rejected pairing. Check its PIN or confirmation prompt.".into())
        }
        DevicePairingResultStatus::AccessDenied
        | DevicePairingResultStatus::AuthenticationNotAllowed => {
            Err("Windows denied pairing. Use Bluetooth Settings to finish pairing.".into())
        }
        _ => Err(format!(
            "Windows couldn't pair this device (status {}).",
            status.0
        )),
    }
}

fn pairing_for_address(address: u64) -> Result<DeviceInformationPairing, String> {
    if let Ok(device) = BluetoothLEDevice::FromBluetoothAddressAsync(address) {
        if let Ok(device) = device.get() {
            if let Ok(info) = device.DeviceInformation() {
                if let Ok(pairing) = info.Pairing() {
                    return Ok(pairing);
                }
            }
        }
    }

    let device = BluetoothDevice::FromBluetoothAddressAsync(address)
        .map_err(|error| format!("Windows couldn't find the Bluetooth device: {error}"))?
        .get()
        .map_err(|error| format!("Windows couldn't open the Bluetooth device: {error}"))?;
    device
        .DeviceInformation()
        .and_then(|info| info.Pairing())
        .map_err(|error| format!("Windows couldn't access device pairing: {error}"))
}

pub fn toggle_bluetooth_device(address: u64, currently_connected: bool) -> Result<(), String> {
    unsafe {
        let radio_params = BLUETOOTH_FIND_RADIO_PARAMS {
            dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
        };
        let mut radio_handle = HANDLE::default();
        let rfind = BluetoothFindFirstRadio(&radio_params, &mut radio_handle)
            .map_err(|_| "Windows couldn't find a Bluetooth radio.".to_string())?;

        let info = BLUETOOTH_DEVICE_INFO {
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

        if any_ok {
            Ok(())
        } else if currently_connected {
            Err("Windows couldn't disconnect this device's Bluetooth services.".into())
        } else {
            Err("Windows couldn't connect this device's Bluetooth services.".into())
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

fn encode_varint_fixed(mut value: u64, out: &mut [u8]) -> bool {
    let last = match out.len().checked_sub(1) {
        Some(i) => i,
        None => return false,
    };
    for (i, byte) in out.iter_mut().enumerate() {
        let mut chunk = (value & 0x7F) as u8;
        value >>= 7;
        if i < last {
            chunk |= 0x80;
        }
        *byte = chunk;
    }
    value == 0
}

fn current_night_light_timestamps() -> (u64, u64) {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let unix_secs = dur.as_secs();
    const UNIX_TO_FILETIME_SECS: u64 = 11_644_473_600;
    let filetime = unix_secs
        .saturating_add(UNIX_TO_FILETIME_SECS)
        .saturating_mul(10_000_000)
        .saturating_add((dur.subsec_nanos() / 100) as u64);
    (unix_secs, filetime)
}

fn build_toggled_night_light_data(
    data: &[u8],
    unix_secs: u64,
    filetime: u64,
) -> Option<(Vec<u8>, bool)> {
    // CloudStore Bond header:
    // 43 42 01 00 0A 02 01 00 2A 06 <5-byte unix varint> 2A 2B 0E <len> 43 42 01 00 ...
    if data.len() < 41 {
        return None;
    }
    if &data[0..4] != &[0x43, 0x42, 0x01, 0x00]
        || &data[8..10] != &[0x2A, 0x06]
        || &data[15..18] != &[0x2A, 0x2B, 0x0E]
        || &data[19..23] != &[0x43, 0x42, 0x01, 0x00]
    {
        return None;
    }

    let currently_on = match data[18] {
        0x15 => true,
        0x13 => false,
        _ => return None,
    };

    let mut out = if currently_on {
        if data.len() < 43 || &data[23..25] != &[0x10, 0x00] {
            return None;
        }
        let mut out = Vec::with_capacity(data.len() - 2);
        out.extend_from_slice(&data[..23]);
        out.extend_from_slice(&data[25..]);
        out[18] = 0x13;
        out
    } else {
        let mut out = Vec::with_capacity(data.len() + 2);
        out.extend_from_slice(&data[..23]);
        out.extend_from_slice(&[0x10, 0x00]);
        out.extend_from_slice(&data[23..]);
        out[18] = 0x15;
        out
    };

    let next_on = !currently_on;
    if !encode_varint_fixed(unix_secs, &mut out[10..15]) {
        return None;
    }

    let tag_start = if next_on { 25 } else { 23 };
    let ts_start = tag_start + 5;
    if out.len() >= ts_start + 9 && &out[tag_start..ts_start] == &[0xD0, 0x0A, 0x02, 0xC6, 0x14] {
        let _ = encode_varint_fixed(filetime, &mut out[ts_start..ts_start + 9]);
    }

    Some((out, next_on))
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
        if size < 41 || size > 4096 {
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
        let (unix_secs, filetime) = current_night_light_timestamps();
        let Some((new_data, next_on)) =
            build_toggled_night_light_data(&data, unix_secs, filetime)
        else {
            let _ = RegCloseKey(hkey);
            return currently_on;
        };

        let wrote_ok = RegSetValueExW(hkey, w!("Data"), 0, REG_BINARY, Some(&new_data)).is_ok();
        let _ = RegCloseKey(hkey);
        if wrote_ok {
            next_on
        } else {
            currently_on
        }
    }
}

pub fn set_keep_awake(enable: bool, keep_screen_on: bool) -> bool {
    let mut flags = ES_CONTINUOUS;
    if enable {
        flags |= ES_SYSTEM_REQUIRED;
        if keep_screen_on {
            flags |= ES_DISPLAY_REQUIRED;
        }
    }
    unsafe { SetThreadExecutionState(flags).0 != 0 }
}

/// Reads display brightness (0..=100) for the currently targeted monitor.
/// External (non-primary) displays use DDC/CI directly so laptop WMI/LCD never hijacks them.
pub fn read_brightness() -> Option<u8> {
    let raw = TARGET_BRIGHTNESS_HMONITOR.load(Ordering::Relaxed);
    let is_primary = TARGET_BRIGHTNESS_IS_PRIMARY.load(Ordering::Relaxed);
    if !is_primary && raw != 0 {
        return read_ddc_brightness_for_hmon(windows::Win32::Graphics::Gdi::HMONITOR(raw as *mut _));
    }
    read_wmi_brightness()
        .or_else(read_lcd_brightness)
        .or_else(read_ddc_brightness)
}

/// Sets display brightness (0..=100) for the currently targeted monitor.
/// External (non-primary) displays use DDC/CI directly so laptop WMI/LCD never hijacks them.
pub fn set_brightness(percent: u8) -> bool {
    let raw = TARGET_BRIGHTNESS_HMONITOR.load(Ordering::Relaxed);
    let is_primary = TARGET_BRIGHTNESS_IS_PRIMARY.load(Ordering::Relaxed);
    set_brightness_for_monitor(raw, is_primary, percent)
}

pub fn brightness_target_matches(raw: isize, is_primary: bool) -> bool {
    TARGET_BRIGHTNESS_HMONITOR.load(Ordering::Relaxed) == raw
        && TARGET_BRIGHTNESS_IS_PRIMARY.load(Ordering::Relaxed) == is_primary
}

pub fn set_brightness_for_monitor(raw: isize, is_primary: bool, percent: u8) -> bool {
    use windows::Win32::Graphics::Gdi::HMONITOR;
    let pct = percent.min(100);
    if !is_primary && raw != 0 {
        return set_ddc_brightness_for_hmon(HMONITOR(raw as *mut _), pct);
    }
    if set_wmi_brightness(pct) || set_lcd_brightness(pct) { return true; }
    let fallback = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let target = if raw != 0 { HMONITOR(raw as *mut _) } else { fallback };
    if set_ddc_brightness_for_hmon(target, pct) { return true; }
    if target != fallback {
        return set_ddc_brightness_for_hmon(fallback, pct);
    }
    false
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

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

static TARGET_BRIGHTNESS_HMONITOR: AtomicIsize = AtomicIsize::new(0);
static TARGET_BRIGHTNESS_IS_PRIMARY: AtomicBool = AtomicBool::new(true);

/// Sets the monitor handle targeted by brightness reads and writes.
/// Passing `is_primary = false` routes directly to DDC/CI for that monitor.
pub fn set_target_brightness_monitor(hmon_raw: isize, is_primary: bool) {
    TARGET_BRIGHTNESS_HMONITOR.store(hmon_raw, Ordering::Relaxed);
    TARGET_BRIGHTNESS_IS_PRIMARY.store(is_primary, Ordering::Relaxed);
}

/// Probes whether a monitor supports software/hardware brightness control.
pub fn monitor_supports_brightness(hmon_raw: isize, is_primary: bool) -> bool {
    if is_primary {
        if read_wmi_brightness().is_some() || read_lcd_brightness().is_some() {
            return true;
        }
    }
    if hmon_raw == 0 {
        return false;
    }
    read_ddc_brightness_for_hmon(windows::Win32::Graphics::Gdi::HMONITOR(hmon_raw as *mut _))
        .is_some()
}

fn target_brightness_hmonitor() -> windows::Win32::Graphics::Gdi::HMONITOR {
    let raw = TARGET_BRIGHTNESS_HMONITOR.load(Ordering::Relaxed);
    if raw != 0 {
        windows::Win32::Graphics::Gdi::HMONITOR(raw as *mut _)
    } else {
        unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
    }
}

fn read_ddc_brightness_for_hmon(hmon: windows::Win32::Graphics::Gdi::HMONITOR) -> Option<u8> {
    unsafe {
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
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
            let clamped = cur.clamp(min, max);
            let pct = (((clamped - min) as f32 / (max - min) as f32) * 100.0).round() as u8;
            Some(pct.min(100))
        } else {
            None
        }
    }
}

fn set_ddc_brightness_for_hmon(hmon: windows::Win32::Graphics::Gdi::HMONITOR, percent: u8) -> bool {
    unsafe {
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_err() || count == 0 {
            return false;
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut monitors).is_err() {
            return false;
        }
        let mut min = 0u32;
        let mut cur = 0u32;
        let mut max = 0u32;
        let success = if GetMonitorBrightness(monitors[0].hPhysicalMonitor, &mut min, &mut cur, &mut max) != 0
            && max > min
        {
            let target = min + (((max - min) as f32 * (percent as f32 / 100.0)).round() as u32);
            SetMonitorBrightness(monitors[0].hPhysicalMonitor, target) != 0
        } else { false };
        let _ = DestroyPhysicalMonitors(&monitors);
        success
    }
}

fn read_ddc_brightness() -> Option<u8> {
    let hmon = target_brightness_hmonitor();
    if let Some(val) = read_ddc_brightness_for_hmon(hmon) {
        return Some(val);
    }
    let fallback = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    if fallback == hmon {
        None
    } else {
        read_ddc_brightness_for_hmon(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OFF: [u8; 41] = [
        0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06,
        0xB9, 0xDA, 0xCE, 0xD9, 0x06,
        0x2A, 0x2B, 0x0E, 0x13,
        0x43, 0x42, 0x01, 0x00,
        0xD0, 0x0A, 0x02, 0xC6, 0x14,
        0xC1, 0xFB, 0xCB, 0x84, 0xB9, 0xF2, 0xE5, 0xEE, 0x01,
        0x00, 0x00, 0x00, 0x00,
    ];

    const SAMPLE_ON: [u8; 43] = [
        0x43, 0x42, 0x01, 0x00, 0x0A, 0x02, 0x01, 0x00, 0x2A, 0x06,
        0x8C, 0xE8, 0xCE, 0xD9, 0x06,
        0x2A, 0x2B, 0x0E, 0x15,
        0x43, 0x42, 0x01, 0x00,
        0x10, 0x00,
        0xD0, 0x0A, 0x02, 0xC6, 0x14,
        0xBE, 0xB9, 0x92, 0x8F, 0xFA, 0xF2, 0xE5, 0xEE, 0x01,
        0x00, 0x00, 0x00, 0x00,
    ];

    #[test]
    fn toggle_night_light_off_to_on_matches_windows_layout() {
        let (out, next_on) =
            build_toggled_night_light_data(&SAMPLE_OFF, 1_798_550_540, 134_430_241_402_952_894)
                .expect("should toggle off -> on");
        assert!(next_on);
        assert_eq!(out.as_slice(), &SAMPLE_ON);
    }

    #[test]
    fn toggle_night_light_on_to_off_matches_windows_layout() {
        let (out, next_on) =
            build_toggled_night_light_data(&SAMPLE_ON, 1_798_548_793, 134_430_223_932_521_921)
                .expect("should toggle on -> off");
        assert!(!next_on);
        assert_eq!(out.as_slice(), &SAMPLE_OFF);
    }

    #[test]
    fn toggle_night_light_rejects_invalid_blob() {
        assert!(build_toggled_night_light_data(&[0u8; 24], 1, 2).is_none());
        let mut bad_header = SAMPLE_OFF;
        bad_header[0] = 0x00;
        assert!(build_toggled_night_light_data(&bad_header, 1, 2).is_none());
        let mut bad_marker = SAMPLE_ON;
        bad_marker[23] = 0xFF;
        assert!(build_toggled_night_light_data(&bad_marker, 1, 2).is_none());
    }
}
