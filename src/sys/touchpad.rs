use super::adjustment::AdjustmentKind;
use std::collections::HashMap;
use std::mem::{offset_of, size_of};
use std::time::{Duration, Instant};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetCaps, HidP_GetUsageValue, HidP_GetUsagesEx, HidP_GetValueCaps, HidP_Input, HIDP_CAPS,
    HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS, PHIDP_PREPARSED_DATA, USAGE_AND_PAGE,
};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU};
use windows::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
    RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE,
    RIDI_PREPARSEDDATA, RID_INPUT, RIM_TYPEHID,
};

const DIGITIZER_PAGE: u16 = 0x0d;
const TOUCHPAD_USAGE: u16 = 0x05;
// HID positions describe the center of the finger. Allow a finger resting
// against the rim to start in a narrow strip, with slight tracking hysteresis.
const EDGE_START: f32 = 0.085;
const EDGE_TRACK: f32 = 0.105;
const MAX_CONTACTS: usize = 5;
const REPORT_GAP: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Default)]
struct Contact {
    id: u32,
    x: f32,
    y: f32,
    confident: bool,
}

#[derive(Clone, Copy, Default)]
struct ContactFrame {
    contacts: [Contact; MAX_CONTACTS],
    len: usize,
}

impl ContactFrame {
    fn as_slice(&self) -> &[Contact] {
        &self.contacts[..self.len]
    }

    fn push(&mut self, contact: Contact) -> bool {
        if self.len == MAX_CONTACTS || self.as_slice().iter().any(|c| c.id == contact.id) {
            return false;
        }
        self.contacts[self.len] = contact;
        self.len += 1;
        true
    }
}

#[derive(Clone, Copy)]
struct Origin {
    contact: Contact,
    blocked: bool,
}

struct Swipe {
    anchor: Contact,
    kind: AdjustmentKind,
    last_steps: i32,
    started: bool,
    suspended: bool,
}

impl Swipe {
    fn new(contact: Contact, kind: AdjustmentKind) -> Self {
        Self {
            anchor: contact,
            kind,
            last_steps: 0,
            started: false,
            suspended: false,
        }
    }

    fn point(&mut self, contact: Contact) -> Option<(AdjustmentKind, i32)> {
        let on_edge = match self.kind {
            AdjustmentKind::Brightness => contact.x <= EDGE_TRACK,
            AdjustmentKind::Volume => contact.x >= 1.0 - EDGE_TRACK,
        };
        if !on_edge {
            self.suspended = true;
            return None;
        }
        if self.suspended {
            *self = Self::new(contact, self.kind);
            return None;
        }
        let dx = (contact.x - self.anchor.x).abs();
        let dy = self.anchor.y - contact.y;
        if !self.started {
            if dy.abs() < 0.012 || dy.abs() < dx {
                return None;
            }
            self.started = true;
        }
        let steps = (dy * 100.0).round() as i32;
        let delta = steps - self.last_steps;
        self.last_steps = steps;
        (delta != 0).then_some((self.kind, delta))
    }
}

#[derive(Default)]
struct EdgeGesture {
    origins: [Option<Origin>; MAX_CONTACTS],
    swipe: Option<Swipe>,
}

impl EdgeGesture {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn feed(&mut self, contacts: &[Contact]) -> Option<(AdjustmentKind, i32)> {
        // Retain each physical contact's first position even if Windows changes
        // its confidence later. Sliding a center touch into an edge cannot arm it.
        for origin in &mut self.origins {
            if origin.is_some_and(|o| !contacts.iter().any(|c| c.id == o.contact.id)) {
                *origin = None;
            }
        }
        for contact in contacts {
            if !self
                .origins
                .iter()
                .flatten()
                .any(|o| o.contact.id == contact.id)
            {
                if let Some(slot) = self.origins.iter_mut().find(|o| o.is_none()) {
                    *slot = Some(Origin {
                        contact: *contact,
                        blocked: false,
                    });
                }
            }
        }

        let mut fingers = contacts.iter().filter(|contact| contact.confident);
        let Some(contact) = fingers.next().copied() else {
            if let Some(swipe) = self.swipe.as_mut() {
                if contacts.iter().any(|c| c.id == swipe.anchor.id) {
                    swipe.suspended = true;
                } else {
                    self.swipe = None;
                }
            }
            return None;
        };
        if fingers.next().is_some() {
            // Only deliberate contacts participate. A resting palm can appear
            // and disappear throughout an otherwise valid one-finger swipe.
            for origin in self.origins.iter_mut().flatten() {
                if contacts
                    .iter()
                    .any(|c| c.id == origin.contact.id && c.confident)
                {
                    origin.blocked = true;
                }
            }
            self.swipe = None;
            return None;
        }
        let origin = self
            .origins
            .iter()
            .flatten()
            .find(|o| o.contact.id == contact.id)?;
        if origin.blocked {
            self.swipe = None;
            return None;
        }
        let kind = if origin.contact.x <= EDGE_START {
            AdjustmentKind::Brightness
        } else if origin.contact.x >= 1.0 - EDGE_START {
            AdjustmentKind::Volume
        } else {
            self.swipe = None;
            return None;
        };
        if self
            .swipe
            .as_ref()
            .is_none_or(|swipe| swipe.anchor.id != contact.id)
        {
            self.swipe = Some(Swipe::new(contact, kind));
        }
        self.swipe.as_mut()?.point(contact)
    }
}

#[derive(Clone, Copy)]
struct HidValue {
    link: u16,
    page: u16,
    usage: u16,
    min: i32,
    max: i32,
    report_id: u8,
}

impl HidValue {
    fn read(self, data: PHIDP_PREPARSED_DATA, report: &[u8]) -> Option<u32> {
        if self.report_id != 0 && report.first().copied() != Some(self.report_id) {
            return None;
        }
        let mut value = 0;
        let status = unsafe {
            HidP_GetUsageValue(
                HidP_Input, self.page, self.link, self.usage, &mut value, data, report,
            )
        };
        (status == HIDP_STATUS_SUCCESS).then_some(value)
    }

    fn normalized(self, data: PHIDP_PREPARSED_DATA, report: &[u8]) -> Option<f32> {
        let value = self.read(data, report)? as i32;
        (self.max > self.min && (self.min..=self.max).contains(&value))
            .then(|| (value - self.min) as f32 / (self.max - self.min) as f32)
    }
}

struct ContactFields {
    x: HidValue,
    y: HidValue,
    id: HidValue,
}

struct Device {
    preparsed: Vec<u64>,
    fields: Vec<ContactFields>,
    count: HidValue,
    gesture: EdgeGesture,
    pending_frame: ContactFrame,
    remaining: usize,
    frame_valid: bool,
    last_report: Option<Instant>,
}

impl Device {
    fn new(handle: HANDLE) -> Option<Self> {
        unsafe {
            let mut length = 0;
            GetRawInputDeviceInfoW(handle, RIDI_PREPARSEDDATA, None, &mut length);
            if length == 0 || length > 65536 {
                return None;
            }
            let mut preparsed = vec![0u64; (length as usize).div_ceil(8)];
            if GetRawInputDeviceInfoW(
                handle,
                RIDI_PREPARSEDDATA,
                Some(preparsed.as_mut_ptr().cast()),
                &mut length,
            ) == u32::MAX
            {
                return None;
            }
            let data = PHIDP_PREPARSED_DATA(preparsed.as_ptr() as isize);
            let mut caps = HIDP_CAPS::default();
            if HidP_GetCaps(data, &mut caps) != HIDP_STATUS_SUCCESS
                || caps.UsagePage != DIGITIZER_PAGE
                || caps.Usage != TOUCHPAD_USAGE
            {
                return None;
            }
            let mut count = caps.NumberInputValueCaps;
            if count == 0 || count > 512 {
                return None;
            }
            let mut values = vec![HIDP_VALUE_CAPS::default(); count as usize];
            if HidP_GetValueCaps(HidP_Input, values.as_mut_ptr(), &mut count, data)
                != HIDP_STATUS_SUCCESS
            {
                return None;
            }
            let find = |cap: &HIDP_VALUE_CAPS, page, usage| -> Option<HidValue> {
                let matches = if cap.IsRange.as_bool() {
                    (cap.Anonymous.Range.UsageMin..=cap.Anonymous.Range.UsageMax).contains(&usage)
                } else {
                    cap.Anonymous.NotRange.Usage == usage
                };
                (cap.UsagePage == page && matches).then_some(HidValue {
                    link: cap.LinkCollection,
                    page,
                    usage,
                    min: cap.LogicalMin,
                    max: cap.LogicalMax,
                    report_id: cap.ReportID,
                })
            };
            let values = &values[..count as usize];
            let contact_count = values
                .iter()
                .find_map(|cap| find(cap, DIGITIZER_PAGE, 0x54))?;
            let mut fields = Vec::new();
            for x in values.iter().filter_map(|cap| find(cap, 1, 0x30)) {
                if x.report_id != contact_count.report_id {
                    continue;
                }
                let linked = |cap: &&HIDP_VALUE_CAPS| {
                    cap.LinkCollection == x.link && cap.ReportID == x.report_id
                };
                let Some(y) = values
                    .iter()
                    .filter(linked)
                    .find_map(|cap| find(cap, 1, 0x31))
                else {
                    continue;
                };
                let Some(id) = values
                    .iter()
                    .filter(linked)
                    .find_map(|cap| find(cap, DIGITIZER_PAGE, 0x51))
                else {
                    continue;
                };
                fields.push(ContactFields { x, y, id });
            }
            fields.sort_by_key(|fields| fields.x.link);
            fields.dedup_by_key(|fields| fields.x.link);
            if fields.is_empty() {
                return None;
            }
            Some(Self {
                preparsed,
                fields,
                count: contact_count,
                gesture: EdgeGesture::default(),
                pending_frame: ContactFrame::default(),
                remaining: 0,
                frame_valid: false,
                last_report: None,
            })
        }
    }

    fn reset(&mut self) {
        self.gesture.reset();
        self.pending_frame = ContactFrame::default();
        self.remaining = 0;
        self.frame_valid = false;
        self.last_report = None;
    }

    fn frame(&mut self, report: &[u8], now: Instant) -> Option<ContactFrame> {
        let data = PHIDP_PREPARSED_DATA(self.preparsed.as_ptr() as isize);
        // Other HID report IDs must not cancel an in-progress swipe.
        let count = self.count.read(data, report)? as usize;
        if self
            .last_report
            .is_some_and(|last| now.saturating_duration_since(last) >= REPORT_GAP)
        {
            // Recover if a final lift report was dropped while the pad became idle.
            self.reset();
        }
        self.last_report = Some(now);

        // Contact Count includes lift reports, not just fingers with Tip set.
        // Hybrid devices report a nonzero Count only on the first packet.
        if count != 0 {
            self.pending_frame = ContactFrame::default();
            self.remaining = count.min(MAX_CONTACTS);
            self.frame_valid = count <= MAX_CONTACTS;
        } else if self.remaining == 0 {
            return Some(ContactFrame::default());
        }
        let records = self.remaining.min(self.fields.len());
        for fields in self.fields.iter().take(records) {
            let mut buttons = [USAGE_AND_PAGE::default(); 16];
            let mut length = buttons.len() as u32;
            let status = unsafe {
                HidP_GetUsagesEx(
                    HidP_Input,
                    fields.x.link,
                    buttons.as_mut_ptr(),
                    &mut length,
                    data,
                    report,
                )
            };
            if status != HIDP_STATUS_SUCCESS {
                self.frame_valid = false;
                continue;
            }
            let buttons = &buttons[..length.min(buttons.len() as u32) as usize];
            let has = |usage| {
                buttons
                    .iter()
                    .any(|button| button.UsagePage == DIGITIZER_PAGE && button.Usage == usage)
            };
            if !has(0x42) {
                continue;
            }
            if let (Some(x), Some(y), Some(id)) = (
                fields.x.normalized(data, report),
                fields.y.normalized(data, report),
                fields.id.read(data, report),
            ) {
                self.frame_valid &= self.pending_frame.push(Contact {
                    id,
                    x,
                    y,
                    confident: has(0x47),
                });
            } else {
                self.frame_valid = false;
            }
        }
        self.remaining -= records;
        (self.remaining == 0 && self.frame_valid).then_some(self.pending_frame)
    }
}

enum CachedDevice {
    Ready(Device),
    RetryAfter(Instant),
}

impl CachedDevice {
    fn open(handle: HANDLE, now: Instant) -> Self {
        Device::new(handle).map_or(
            Self::RetryAfter(now + Duration::from_millis(750)),
            Self::Ready,
        )
    }
}

/// Only the digitizer collection is registered. No mouse or keyboard hook,
/// thread, polling timer, or per-report allocation is needed.
#[derive(Default)]
pub struct TouchpadInput {
    devices: HashMap<isize, CachedDevice>,
    buffer: Vec<u64>,
    engaged: bool,
}

impl TouchpadInput {
    pub fn register(hwnd: HWND, enabled: bool) -> bool {
        let device = RAWINPUTDEVICE {
            usUsagePage: DIGITIZER_PAGE,
            usUsage: TOUCHPAD_USAGE,
            dwFlags: if enabled {
                RIDEV_INPUTSINK | RIDEV_DEVNOTIFY
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if enabled { hwnd } else { HWND::default() },
        };
        unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32).is_ok() }
    }

    pub fn device_changed(&mut self, handle: LPARAM) {
        self.devices.remove(&handle.0);
    }

    fn modifier_held() -> bool {
        unsafe {
            GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 && GetAsyncKeyState(VK_MENU.0 as i32) < 0
        }
    }

    pub fn check_release(&mut self) {
        if self.engaged && !Self::modifier_held() {
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        if self.engaged {
            for entry in self.devices.values_mut() {
                if let CachedDevice::Ready(device) = entry {
                    device.reset();
                }
            }
            self.engaged = false;
        }
    }

    pub fn input(&mut self, input: LPARAM) -> Option<[(AdjustmentKind, i32); 2]> {
        if !Self::modifier_held() {
            self.reset();
            return None;
        }
        self.engaged = true;
        let handle = HRAWINPUT(input.0 as *mut _);
        let header_size = size_of::<RAWINPUTHEADER>() as u32;
        let mut length = 0;
        unsafe {
            GetRawInputData(handle, RID_INPUT, None, &mut length, header_size);
            if length < header_size + 8 || length > 65536 {
                return None;
            }
            self.buffer.resize((length as usize).div_ceil(8), 0);
            if GetRawInputData(
                handle,
                RID_INPUT,
                Some(self.buffer.as_mut_ptr().cast()),
                &mut length,
                header_size,
            ) != length
            {
                return None;
            }
            let header = self.buffer.as_ptr().cast::<RAWINPUTHEADER>().read();
            if header.dwType != RIM_TYPEHID.0 {
                return None;
            }
            let bytes =
                std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), length as usize);
            let offset = offset_of!(RAWINPUT, data);
            let report_size =
                u32::from_ne_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?) as usize;
            let count =
                u32::from_ne_bytes(bytes.get(offset + 4..offset + 8)?.try_into().ok()?) as usize;
            if report_size == 0 || count == 0 {
                return None;
            }
            let end = (offset + 8).checked_add(report_size.checked_mul(count)?)?;
            let reports = bytes.get(offset + 8..end)?;
            let now = Instant::now();
            let entry = self
                .devices
                .entry(header.hDevice.0 as isize)
                .or_insert_with(|| CachedDevice::open(header.hDevice, now));
            if matches!(entry, CachedDevice::RetryAfter(deadline) if now >= *deadline) {
                *entry = CachedDevice::open(header.hDevice, now);
            }
            let CachedDevice::Ready(device) = entry else {
                return None;
            };
            let mut totals = [(AdjustmentKind::Brightness, 0), (AdjustmentKind::Volume, 0)];
            let mut last = None;
            for report in reports.chunks_exact(report_size) {
                if let Some(frame) = device.frame(report, now) {
                    if let Some((kind, delta)) = device.gesture.feed(frame.as_slice()) {
                        let index = if kind == AdjustmentKind::Brightness {
                            0
                        } else {
                            1
                        };
                        totals[index].1 += delta;
                        last = Some(kind);
                    }
                }
            }
            // Apply both controls if Windows coalesces a lift and a new swipe
            // on the opposite edge into a single message. The newest is last.
            if last == Some(AdjustmentKind::Brightness) {
                totals.swap(0, 1);
            }
            last.map(|_| totals)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finger(x: f32, y: f32) -> Contact {
        Contact {
            id: 0,
            x,
            y,
            confident: true,
        }
    }

    fn palm() -> Contact {
        Contact {
            id: 1,
            x: 0.783,
            y: 0.971,
            confident: false,
        }
    }

    #[test]
    fn only_extreme_edge_starts_and_narrow_tracking_strip_adjust() {
        let mut gesture = EdgeGesture::default();
        for x in [0.10, 0.20, 0.50, 0.80, 0.90] {
            assert_eq!(gesture.feed(&[finger(x, 0.7)]), None);
            assert_eq!(gesture.feed(&[finger(x, 0.5)]), None);
            assert_eq!(gesture.feed(&[finger(0.02, 0.3)]), None);
            gesture.feed(&[]);
        }
        // The observed left-edge finger started at x=.073 and drifted to .087.
        gesture.feed(&[finger(0.073, 0.7)]);
        assert_eq!(
            gesture.feed(&[finger(0.087, 0.6)]),
            Some((AdjustmentKind::Brightness, 10))
        );
        assert_eq!(gesture.feed(&[finger(0.15, 0.5)]), None);
        assert_eq!(gesture.feed(&[finger(0.03, 0.4)]), None);
        assert_eq!(
            gesture.feed(&[finger(0.03, 0.3)]),
            Some((AdjustmentKind::Brightness, 10))
        );
        gesture.feed(&[]);
        gesture.feed(&[finger(0.920, 0.4)]);
        assert_eq!(
            gesture.feed(&[finger(0.918, 0.6)]),
            Some((AdjustmentKind::Volume, -20))
        );
    }

    #[test]
    fn resting_palm_does_not_cancel_an_edge_swipe_or_prevent_a_new_one() {
        let mut gesture = EdgeGesture::default();
        // Replay the low-confidence second contact seen in the laptop trace.
        gesture.feed(&[finger(0.073, 0.633)]);
        assert_eq!(
            gesture.feed(&[finger(0.071, 0.503)]),
            Some((AdjustmentKind::Brightness, 13))
        );
        assert_eq!(
            gesture.feed(&[finger(0.073, 0.443), palm()]),
            Some((AdjustmentKind::Brightness, 6))
        );
        assert_eq!(
            gesture.feed(&[finger(0.073, 0.533)]),
            Some((AdjustmentKind::Brightness, -9))
        );
        gesture.feed(&[palm()]); // finger lifted while the palm remains
        assert_eq!(gesture.feed(&[palm(), finger(0.996, 0.2)]), None);
        assert_eq!(
            gesture.feed(&[palm(), finger(0.960, 0.4)]),
            Some((AdjustmentKind::Volume, -20))
        );
    }

    #[test]
    fn confidence_changes_and_real_multifinger_contacts_do_not_rearm_mid_contact() {
        let mut gesture = EdgeGesture::default();
        let unconfident = |x, y| Contact {
            confident: false,
            ..finger(x, y)
        };
        gesture.feed(&[unconfident(0.20, 0.6)]);
        assert_eq!(gesture.feed(&[finger(0.02, 0.4)]), None);
        assert_eq!(gesture.feed(&[finger(0.02, 0.2)]), None);
        gesture.feed(&[]);

        gesture.feed(&[finger(0.02, 0.7)]);
        assert_eq!(
            gesture.feed(&[finger(0.02, 0.6)]),
            Some((AdjustmentKind::Brightness, 10))
        );
        assert_eq!(gesture.feed(&[unconfident(0.02, 0.5)]), None);
        assert_eq!(gesture.feed(&[finger(0.02, 0.4)]), None);
        assert_eq!(
            gesture.feed(&[finger(0.02, 0.3)]),
            Some((AdjustmentKind::Brightness, 10))
        );
        let second = Contact {
            id: 1,
            ..finger(0.98, 0.4)
        };
        assert_eq!(gesture.feed(&[finger(0.02, 0.2), second]), None);
        assert_eq!(gesture.feed(&[finger(0.02, 0.1)]), None);
        // A different physical finger starts at the edge after the rejected finger lifts.
        let new = |y| Contact {
            id: 2,
            ..finger(0.98, y)
        };
        assert_eq!(gesture.feed(&[new(0.4)]), None);
        assert_eq!(
            gesture.feed(&[new(0.5)]),
            Some((AdjustmentKind::Volume, -10))
        );
    }

    #[test]
    #[ignore = "interactive check: hold Ctrl+Alt and try both edges and the center"]
    fn live_edge_recognizer() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer, SetTimer,
            HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WM_TIMER,
        };
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Kaze edge check"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(TouchpadInput::register(window, true));
            assert_ne!(SetTimer(window, 1, 45000, None), 0);
            println!(
                "Listening for Ctrl+Alt edge swipes for 45 seconds. No device levels are changed."
            );
            let mut touchpad = TouchpadInput::default();
            let mut count = [0u32; 2];
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, window, 0, 0).as_bool() {
                if msg.message == WM_TIMER {
                    break;
                }
                if msg.message == WM_INPUT {
                    if let Some(adjustments) = touchpad.input(msg.lParam) {
                        for (kind, delta) in adjustments {
                            if delta != 0 {
                                let index = if kind == AdjustmentKind::Brightness {
                                    0
                                } else {
                                    1
                                };
                                count[index] += 1;
                                if count[index] % 15 == 1 {
                                    println!("{kind:?}: {delta:+} ({} updates)", count[index]);
                                }
                            }
                        }
                    }
                }
                DispatchMessageW(&msg);
            }
            TouchpadInput::register(window, false);
            let _ = KillTimer(window, 1);
            let _ = DestroyWindow(window);
            println!(
                "Brightness updates: {}; volume updates: {}",
                count[0], count[1]
            );
        }
    }

    #[test]
    #[ignore = "requires a connected Windows Precision Touchpad"]
    fn connected_touchpad_descriptor_decodes_synthetic_edge_contacts() {
        use windows::Win32::Devices::HumanInterfaceDevice::{
            HidP_InitializeReportForID, HidP_SetUsageValue, HidP_SetUsages,
        };
        use windows::Win32::UI::Input::{GetRawInputDeviceList, RAWINPUTDEVICELIST};

        unsafe {
            let mut count = 0;
            let size = size_of::<RAWINPUTDEVICELIST>() as u32;
            GetRawInputDeviceList(None, &mut count, size);
            let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
            assert_ne!(
                GetRawInputDeviceList(Some(devices.as_mut_ptr()), &mut count, size),
                u32::MAX
            );
            let mut device = devices
                .iter()
                .filter(|device| device.dwType == RIM_TYPEHID)
                .find_map(|device| Device::new(device.hDevice))
                .expect("touchpad HID descriptor");
            let data = PHIDP_PREPARSED_DATA(device.preparsed.as_ptr() as isize);
            let mut caps = HIDP_CAPS::default();
            assert_eq!(HidP_GetCaps(data, &mut caps), HIDP_STATUS_SUCCESS);
            let build_report = |device: &Device, contacts: &[(Contact, bool)]| {
                let mut report = vec![0u8; caps.InputReportByteLength as usize];
                assert_eq!(
                    HidP_InitializeReportForID(
                        HidP_Input,
                        device.fields[0].x.report_id,
                        data,
                        &mut report
                    ),
                    HIDP_STATUS_SUCCESS
                );
                let value = |field: HidValue, frac: f32| {
                    (field.min as f32 + (field.max - field.min) as f32 * frac).round() as u32
                };
                let mut set = |field: HidValue, raw| {
                    assert_eq!(
                        HidP_SetUsageValue(
                            HidP_Input,
                            field.page,
                            field.link,
                            field.usage,
                            raw,
                            data,
                            &mut report
                        ),
                        HIDP_STATUS_SUCCESS
                    );
                };
                set(device.count, contacts.len() as u32);
                for (fields, (contact, _)) in device.fields.iter().zip(contacts) {
                    set(fields.id, contact.id);
                    set(fields.x, value(fields.x, contact.x));
                    set(fields.y, value(fields.y, contact.y));
                }
                for (fields, (contact, down)) in device.fields.iter().zip(contacts) {
                    if !down {
                        continue;
                    }
                    let mut usages = [0x42, 0x47];
                    let mut length = if contact.confident { 2 } else { 1 };
                    assert_eq!(
                        HidP_SetUsages(
                            HidP_Input,
                            DIGITIZER_PAGE,
                            fields.x.link,
                            usages.as_mut_ptr(),
                            &mut length,
                            data,
                            &mut report
                        ),
                        HIDP_STATUS_SUCCESS
                    );
                }
                report
            };
            let time = Instant::now();
            for (x, expected) in [
                (0.073, AdjustmentKind::Brightness),
                (0.920, AdjustmentKind::Volume),
            ] {
                let start = device
                    .frame(&build_report(&device, &[(finger(x, 0.7), true)]), time)
                    .unwrap();
                assert_eq!(device.gesture.feed(start.as_slice()), None);
                let moved = device
                    .frame(&build_report(&device, &[(finger(x, 0.6), true)]), time)
                    .unwrap();
                assert_eq!(device.gesture.feed(moved.as_slice()), Some((expected, 10)));
                if device.fields.len() >= 2 {
                    let moved = device
                        .frame(
                            &build_report(&device, &[(finger(x, 0.5), true), (palm(), true)]),
                            time,
                        )
                        .unwrap();
                    assert_eq!(device.gesture.feed(moved.as_slice()), Some((expected, 10)));
                }
                let released = device
                    .frame(&build_report(&device, &[(finger(x, 0.5), false)]), time)
                    .unwrap();
                assert!(released.as_slice().is_empty());
                device.gesture.feed(released.as_slice());
            }

            // A new attempt can reuse an ID even if a lift packet was missed.
            let start = device
                .frame(&build_report(&device, &[(finger(0.3, 0.7), true)]), time)
                .unwrap();
            assert_eq!(device.gesture.feed(start.as_slice()), None);
            let later = time + REPORT_GAP;
            let start = device
                .frame(&build_report(&device, &[(finger(0.03, 0.7), true)]), later)
                .unwrap();
            assert_eq!(device.gesture.feed(start.as_slice()), None);
            let moved = device
                .frame(&build_report(&device, &[(finger(0.03, 0.6), true)]), later)
                .unwrap();
            assert_eq!(
                device.gesture.feed(moved.as_slice()),
                Some((AdjustmentKind::Brightness, 10))
            );
        }
    }
}
