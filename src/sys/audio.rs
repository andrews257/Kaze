use std::ffi::c_void;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole,
    DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceItem {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct AudioState {
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    pub device_name: String,
    pub outputs: Vec<AudioDeviceItem>,

    pub mic_available: bool,
    pub mic_volume: f32,
    pub mic_muted: bool,
    pub mic_peak: f32,
    pub mic_device_name: String,
    pub inputs: Vec<AudioDeviceItem>,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            volume: 0.5,
            muted: false,
            peak: 0.0,
            device_name: "Default Audio".to_string(),
            outputs: Vec::new(),
            mic_available: false,
            mic_volume: 0.8,
            mic_muted: false,
            mic_peak: 0.0,
            mic_device_name: "No Microphone".to_string(),
            inputs: Vec::new(),
        }
    }
}

unsafe fn create_enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
}

unsafe fn device_id(device: &IMMDevice) -> Option<String> {
    let pwstr = device.GetId().ok()?;
    let id = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0.cast()));
    id
}

unsafe fn device_friendly_name(device: &IMMDevice) -> Option<String> {
    let store = device.OpenPropertyStore(STGM_READ).ok()?;
    let mut prop = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let s = prop.to_string();
    let _ = PropVariantClear(&mut prop);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

unsafe fn enumerate_devices(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Vec<AudioDeviceItem> {
    let default_id = enumerator
        .GetDefaultAudioEndpoint(flow, eConsole)
        .ok()
        .and_then(|d| device_id(&d));

    let Ok(collection) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
        return Vec::new();
    };
    let count = collection.GetCount().unwrap_or(0);
    let mut items = Vec::with_capacity(count as usize);

    for i in 0..count {
        let Ok(dev) = collection.Item(i) else {
            continue;
        };
        let Some(id) = device_id(&dev) else {
            continue;
        };
        let name = device_friendly_name(&dev).unwrap_or_else(|| "Audio Device".to_string());
        let is_default = default_id.as_deref() == Some(id.as_str());
        items.push(AudioDeviceItem {
            id,
            name,
            is_default,
        });
    }

    // Keep natural stable order so switching default devices never teleports rows.
    items.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    items
}

#[derive(Default)]
pub struct AudioPoller {
    enumerator: Option<IMMDeviceEnumerator>,
    render_id: Option<String>,
    render_name: String,
    capture_id: Option<String>,
    capture_name: String,
}

impl AudioPoller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn poll(&mut self, include_device_lists: bool) -> AudioState {
        unsafe {
            if self.enumerator.is_none() {
                self.enumerator = create_enumerator().ok();
            }
            let Some(enumerator) = self.enumerator.as_ref() else {
                return AudioState::default();
            };

            let mut state = AudioState::default();
            let mut enumerator_ok = false;

            if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                enumerator_ok = true;
                if let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                        state.volume = v.clamp(0.0, 1.0);
                    }
                    if let Ok(m) = ep_vol.GetMute() {
                        state.muted = m.as_bool();
                    }
                }
                if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                    if let Ok(p) = meter.GetPeakValue() {
                        state.peak = p.clamp(0.0, 1.0);
                    }
                }
                let id = device_id(&device);
                if include_device_lists || id != self.render_id || self.render_name.is_empty() {
                    self.render_id = id;
                    self.render_name = device_friendly_name(&device)
                        .unwrap_or_else(|| "Default Audio".to_string());
                }
                state.device_name = self.render_name.clone();
            } else {
                self.render_id = None;
                self.render_name.clear();
            }

            if let Ok(mic) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
                enumerator_ok = true;
                state.mic_available = true;
                if let Ok(ep_vol) = mic.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                        state.mic_volume = v.clamp(0.0, 1.0);
                    }
                    if let Ok(m) = ep_vol.GetMute() {
                        state.mic_muted = m.as_bool();
                    }
                }
                if let Ok(meter) = mic.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                    if let Ok(p) = meter.GetPeakValue() {
                        state.mic_peak = p.clamp(0.0, 1.0);
                    }
                }
                let id = device_id(&mic);
                if include_device_lists || id != self.capture_id || self.capture_name.is_empty() {
                    self.capture_id = id;
                    self.capture_name = device_friendly_name(&mic)
                        .unwrap_or_else(|| "Default Microphone".to_string());
                }
                state.mic_device_name = self.capture_name.clone();
            } else {
                self.capture_id = None;
                self.capture_name.clear();
            }

            if include_device_lists {
                state.outputs = enumerate_devices(enumerator, eRender);
                state.inputs = enumerate_devices(enumerator, eCapture);
            }

            if !enumerator_ok && !include_device_lists {
                // Force fresh enumerator creation on next poll if endpoints transiently failed.
                self.enumerator = None;
            }

            state
        }
    }
}

#[allow(dead_code)]
pub fn read_audio_state(include_device_lists: bool) -> AudioState {
    unsafe {
        let Ok(enumerator) = create_enumerator() else {
            return AudioState::default();
        };

        let mut state = AudioState::default();

        if let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            if let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                    state.volume = v.clamp(0.0, 1.0);
                }
                if let Ok(m) = ep_vol.GetMute() {
                    state.muted = m.as_bool();
                }
            }
            if let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                if let Ok(p) = meter.GetPeakValue() {
                    state.peak = p.clamp(0.0, 1.0);
                }
            }
            if let Some(name) = device_friendly_name(&device) {
                state.device_name = name;
            }
        }

        if let Ok(mic) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) {
            state.mic_available = true;
            if let Ok(ep_vol) = mic.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if let Ok(v) = ep_vol.GetMasterVolumeLevelScalar() {
                    state.mic_volume = v.clamp(0.0, 1.0);
                }
                if let Ok(m) = ep_vol.GetMute() {
                    state.mic_muted = m.as_bool();
                }
            }
            if let Ok(meter) = mic.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) {
                if let Ok(p) = meter.GetPeakValue() {
                    state.mic_peak = p.clamp(0.0, 1.0);
                }
            }
            if let Some(name) = device_friendly_name(&mic) {
                state.mic_device_name = name;
            } else {
                state.mic_device_name = "Default Microphone".to_string();
            }
        }

        if include_device_lists {
            state.outputs = enumerate_devices(&enumerator, eRender);
            state.inputs = enumerate_devices(&enumerator, eCapture);
        }

        state
    }
}

pub fn set_master_volume(val: f32) -> bool {
    let clamped = val.clamp(0.0, 1.0);
    unsafe {
        let Ok(enumerator) = create_enumerator() else {
            return false;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        if let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            if ep_vol.SetMasterVolumeLevelScalar(clamped, std::ptr::null()).is_err() { return false; }
            if clamped > 0.01 {
                return ep_vol.SetMute(false, std::ptr::null()).is_ok();
            }
            return true;
        }
        false
    }
}

pub fn toggle_mute() -> Option<bool> {
    unsafe {
        let enumerator = create_enumerator().ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let ep_vol = device
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .ok()?;
        let current = ep_vol.GetMute().ok()?.as_bool();
        let next = !current;
        ep_vol.SetMute(next, std::ptr::null()).ok()?;
        Some(next)
    }
}

pub fn set_mic_volume(val: f32) {
    let clamped = val.clamp(0.0, 1.0);
    unsafe {
        let Ok(enumerator) = create_enumerator() else {
            return;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) else {
            return;
        };
        if let Ok(ep_vol) = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            let _ = ep_vol.SetMasterVolumeLevelScalar(clamped, std::ptr::null());
            if clamped > 0.01 {
                let _ = ep_vol.SetMute(false, std::ptr::null());
            }
        }
    }
}

pub fn toggle_mic_mute() -> Option<bool> {
    unsafe {
        let enumerator = create_enumerator().ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole).ok()?;
        let ep_vol = device
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .ok()?;
        let current = ep_vol.GetMute().ok()?.as_bool();
        let next = !current;
        ep_vol.SetMute(next, std::ptr::null()).ok()?;
        Some(next)
    }
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

#[repr(C)]
struct IPolicyConfigVtbl {
    base: windows::core::IUnknown_Vtbl,
    get_mix_format: *const c_void,
    get_device_format: *const c_void,
    reset_device_format: *const c_void,
    set_device_format: *const c_void,
    get_processing_period: *const c_void,
    set_processing_period: *const c_void,
    get_share_mode: *const c_void,
    set_share_mode: *const c_void,
    get_property_value: *const c_void,
    set_property_value: *const c_void,
    set_default_endpoint:
        unsafe extern "system" fn(this: *mut c_void, device_id: PCWSTR, role: ERole) -> HRESULT,
    set_endpoint_visibility: *const c_void,
}

/// Switches the Windows default audio endpoint across Console, Multimedia, and Communications roles.
pub fn set_default_audio_device(device_id: &str) -> bool {
    if device_id.is_empty() {
        return false;
    }
    let wide: Vec<u16> = device_id.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let Ok(unknown) = CoCreateInstance::<_, IUnknown>(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
        else {
            return false;
        };
        let mut policy_ptr: *mut c_void = std::ptr::null_mut();
        if unknown.query(&IID_IPOLICY_CONFIG, &mut policy_ptr).is_err() || policy_ptr.is_null() {
            return false;
        }
        let vtbl = *(policy_ptr as *const *const IPolicyConfigVtbl);
        let mut ok = true;
        for role in [eConsole, eMultimedia, eCommunications] {
            let hr = ((*vtbl).set_default_endpoint)(policy_ptr, PCWSTR(wide.as_ptr()), role);
            if hr.is_err() {
                ok = false;
            }
        }
        // Wrap in IUnknown to Release once cleanly
        let _owned = IUnknown::from_raw(policy_ptr);
        ok
    }
}
