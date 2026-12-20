use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, BOOL, FILETIME, HMODULE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICE_PRIMARY_DEVICE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Wmi::{
    IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};
use windows::core::{s, w, BSTR, PCWSTR};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatsSort {
    Cpu,
    Ram,
}

impl Default for StatsSort {
    fn default() -> Self {
        Self::Ram
    }
}

#[derive(Debug, Clone, Default)]
pub struct AppUsageItem {
    pub name: String,
    pub count: u32,
    pub cpu_pct: f32,
    pub ram_mb: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeedTestPhase {
    Idle,
    Ping,
    Download,
    Upload,
    Done,
    Error(String),
}

impl Default for SpeedTestPhase {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpeedTestState {
    pub running: bool,
    pub phase: SpeedTestPhase,
    pub progress: f32,
    pub ping_ms: Option<f32>,
    pub download_mbps: Option<f32>,
    pub upload_mbps: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct StatsSnapshot {
    pub cpu_pct: f32,
    pub gpu_pct: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub cpu_name: String,
    pub gpu_name: String,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub logical_cores: u32,
    pub top_apps: Vec<AppUsageItem>,
    pub speed: SpeedTestState,
}

type NvmlInitFn = unsafe extern "system" fn() -> i32;
type NvmlShutdownFn = unsafe extern "system" fn() -> i32;
type NvmlDeviceByIndexFn = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
type NvmlDeviceTempFn = unsafe extern "system" fn(*mut c_void, u32, *mut u32) -> i32;

struct NvmlProbe {
    module: HMODULE,
    device: *mut c_void,
    get_temp: NvmlDeviceTempFn,
    shutdown: Option<NvmlShutdownFn>,
}

// SAFETY: Only accessed from the single StatsCollector on the worker thread.
unsafe impl Send for NvmlProbe {}

impl NvmlProbe {
    fn try_load() -> Option<Self> {
        unsafe {
            let module = LoadLibraryW(w!("nvml.dll")).ok()?;
            let init = GetProcAddress(module, s!("nvmlInit_v2"))
                .map(|p| std::mem::transmute::<_, NvmlInitFn>(p));
            let by_idx = GetProcAddress(module, s!("nvmlDeviceGetHandleByIndex_v2"))
                .map(|p| std::mem::transmute::<_, NvmlDeviceByIndexFn>(p));
            let get_temp = GetProcAddress(module, s!("nvmlDeviceGetTemperature"))
                .map(|p| std::mem::transmute::<_, NvmlDeviceTempFn>(p));
            let shutdown = GetProcAddress(module, s!("nvmlShutdown"))
                .map(|p| std::mem::transmute::<_, NvmlShutdownFn>(p));
            let (Some(init), Some(by_idx), Some(get_temp)) = (init, by_idx, get_temp) else {
                let _ = FreeLibrary(module);
                return None;
            };
            if init() != 0 {
                let _ = FreeLibrary(module);
                return None;
            }
            let mut device: *mut c_void = std::ptr::null_mut();
            if by_idx(0, &mut device) != 0 || device.is_null() {
                if let Some(sd) = shutdown {
                    let _ = sd();
                }
                let _ = FreeLibrary(module);
                return None;
            }
            Some(Self {
                module,
                device,
                get_temp,
                shutdown,
            })
        }
    }

    fn read_temp_c(&self) -> Option<f32> {
        let mut temp = 0u32;
        let rc = unsafe { (self.get_temp)(self.device, 0, &mut temp) };
        if rc == 0 && (5..=120).contains(&temp) {
            Some(temp as f32)
        } else {
            None
        }
    }
}

impl Drop for NvmlProbe {
    fn drop(&mut self) {
        unsafe {
            if let Some(sd) = self.shutdown {
                let _ = sd();
            }
            let _ = FreeLibrary(self.module);
        }
    }
}

struct AcpiTempProbe {
    services: Option<IWbemServices>,
    disabled: bool,
}

impl AcpiTempProbe {
    const fn new() -> Self {
        Self {
            services: None,
            disabled: false,
        }
    }

    fn read_temp_c(&mut self) -> Option<f32> {
        if self.disabled {
            return None;
        }
        unsafe {
            if self.services.is_none() {
                let locator: IWbemLocator =
                    match CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) {
                        Ok(l) => l,
                        Err(_) => {
                            self.disabled = true;
                            return None;
                        }
                    };
                let ns = BSTR::from("ROOT\\WMI");
                let svc = match locator.ConnectServer(
                    &ns,
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                ) {
                    Ok(s) => s,
                    Err(_) => {
                        self.disabled = true;
                        return None;
                    }
                };
                const RPC_C_AUTHN_WINNT: u32 = 10;
                let _ = CoSetProxyBlanket(
                    &svc,
                    RPC_C_AUTHN_WINNT,
                    0,
                    PCWSTR::null(),
                    RPC_C_AUTHN_LEVEL_CALL,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                );
                self.services = Some(svc);
            }
            let svc = self.services.as_ref()?;
            let wql = BSTR::from("WQL");
            let query = BSTR::from("SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature");
            let Ok(enumerator) = svc.ExecQuery(
                &wql,
                &query,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            ) else {
                self.disabled = true;
                self.services = None;
                return None;
            };
            let mut best: Option<f32> = None;
            let mut objs = [None; 1];
            let mut returned = 0u32;
            while enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned).is_ok() && returned > 0 {
                if let Some(obj) = objs[0].take() {
                    let mut val = windows::core::VARIANT::default();
                    if obj.Get(w!("CurrentTemperature"), 0, &mut val, None, None).is_ok() {
                        if let Ok(raw) = u32::try_from(&val) {
                            let c = (raw as f32 / 10.0) - 273.15;
                            if (15.0..=115.0).contains(&c) {
                                best = Some(best.map_or(c, |prev| prev.max(c)));
                            }
                        }
                    }
                }
            }
            if best.is_none() {
                // Avoid repeated WMI calls when Windows restricts thermal zones or reports invalid values.
                self.disabled = true;
                self.services = None;
            }
            best
        }
    }
}

pub struct StatsCollector {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    logical_cores: u32,
    cpu_name: String,
    gpu_name: String,
    nvml: Option<NvmlProbe>,
    nvml_tried: bool,
    acpi_temp: AcpiTempProbe,

    pdh_query: isize,
    gpu_counter: isize,

    prev_proc_times: HashMap<u32, u64>,
    prev_proc_sample: Instant,
}

impl StatsCollector {
    pub fn new() -> Self {
        let mut sys_info = SYSTEM_INFO::default();
        unsafe {
            GetSystemInfo(&mut sys_info);
        }
        let logical_cores = sys_info.dwNumberOfProcessors.max(1);

        let (idle, kernel, user) = read_system_times();

        let mut pdh_query = 0isize;
        let mut gpu_counter = 0isize;
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut pdh_query) == 0 {
                if PdhAddEnglishCounterW(
                    pdh_query,
                    w!("\\GPU Engine(*)\\Utilization Percentage"),
                    0,
                    &mut gpu_counter,
                ) == 0
                {
                    let _ = PdhCollectQueryData(pdh_query);
                } else {
                    let _ = PdhCloseQuery(pdh_query);
                    pdh_query = 0;
                    gpu_counter = 0;
                }
            }
        }

        Self {
            prev_idle: idle,
            prev_kernel: kernel,
            prev_user: user,
            logical_cores,
            cpu_name: read_cpu_name(),
            gpu_name: read_active_gpu_name(),
            nvml: None,
            nvml_tried: false,
            acpi_temp: AcpiTempProbe::new(),
            pdh_query,
            gpu_counter,
            prev_proc_times: HashMap::with_capacity(192),
            prev_proc_sample: Instant::now(),
        }
    }

    /// Resets CPU/process delta baselines (used when reopening Stats after being idle).
    pub fn reset_baseline(&mut self) {
        let (idle, kernel, user) = read_system_times();
        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;
        self.prev_proc_times.clear();
        self.prev_proc_sample = Instant::now();
        // Refresh the active display adapter so Eco/Standard/Ultimate GPU mode changes reflect immediately.
        self.sync_active_gpu();
    }

    fn sync_active_gpu(&mut self) {
        let active = read_active_gpu_name();
        if active != self.gpu_name {
            self.gpu_name = active;
            // Drop NVML if the active GPU is no longer NVIDIA so we never wake a powered-off/sleeping dGPU.
            let lower = self.gpu_name.to_ascii_lowercase();
            let is_nvidia = lower.contains("nvidia") || lower.contains("rtx") || lower.contains("gtx");
            if !is_nvidia {
                self.nvml = None;
                self.nvml_tried = false;
            }
        }
    }

    pub fn poll(&mut self, include_apps: bool, sort: StatsSort) -> StatsSnapshot {
        let (idle, kernel, user) = read_system_times();
        let d_idle = idle.saturating_sub(self.prev_idle);
        let d_kernel = kernel.saturating_sub(self.prev_kernel);
        let d_user = user.saturating_sub(self.prev_user);
        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;

        let total_sys = d_kernel.saturating_add(d_user);
        let cpu_pct = if total_sys > 0 {
            let active = total_sys.saturating_sub(d_idle);
            ((active as f64 / total_sys as f64) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };

        let (ram_pct, ram_used_gb, ram_total_gb) = read_memory_status();
        let gpu_pct = self.read_gpu_pct();
        let gpu_lower = self.gpu_name.to_ascii_lowercase();
        let is_nvidia_active = gpu_lower.contains("nvidia")
            || gpu_lower.contains("rtx")
            || gpu_lower.contains("gtx");
        if is_nvidia_active && !self.nvml_tried {
            self.nvml_tried = true;
            self.nvml = NvmlProbe::try_load();
        } else if !is_nvidia_active && self.nvml.is_some() {
            self.nvml = None;
            self.nvml_tried = false;
        }
        let gpu_temp_c = self.nvml.as_ref().and_then(|n| n.read_temp_c());
        let cpu_temp_c = self.acpi_temp.read_temp_c();

        let top_apps = if include_apps {
            self.collect_top_apps(sort)
        } else {
            Vec::new()
        };

        StatsSnapshot {
            cpu_pct,
            gpu_pct,
            cpu_temp_c,
            gpu_temp_c,
            cpu_name: self.cpu_name.clone(),
            gpu_name: self.gpu_name.clone(),
            ram_pct,
            ram_used_gb,
            ram_total_gb,
            logical_cores: self.logical_cores,
            top_apps,
            speed: SpeedTestState::default(),
        }
    }

    fn read_gpu_pct(&mut self) -> Option<f32> {
        if self.pdh_query == 0 || self.gpu_counter == 0 {
            return None;
        }
        unsafe {
            if PdhCollectQueryData(self.pdh_query) != 0 {
                return None;
            }
            let mut buf_size = 0u32;
            let mut item_count = 0u32;
            let status = PdhGetFormattedCounterArrayW(
                self.gpu_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                None,
            );
            if status != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
                return Some(0.0);
            }

            let mut buf = vec![0u8; buf_size as usize];
            let res = PdhGetFormattedCounterArrayW(
                self.gpu_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                Some(buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>()),
            );
            if res != 0 {
                return None;
            }

            let items = std::slice::from_raw_parts(
                buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                item_count as usize,
            );

            // Group utilization by engtype (3D, Copy, VideoDecode, etc.) and take the highest engine load,
            // matching Windows Task Manager's GPU headline utilization.
            let mut engine_totals: HashMap<String, f64> = HashMap::new();
            for item in items {
                if item.FmtValue.CStatus != 0 {
                    continue;
                }
                let val = item.FmtValue.Anonymous.doubleValue;
                if !val.is_finite() || val <= 0.0 {
                    continue;
                }
                let name = if !item.szName.is_null() {
                    item.szName.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                // Group by physical GPU + engine instance (everything after "pid_<n>_") so multiple GPUs
                // or multiple 3D engines are never summed across each other.
                let eng = if let Some(pos) = name.find("_luid_") {
                    &name[pos + 1..]
                } else {
                    name.as_str()
                };
                *engine_totals.entry(eng.to_string()).or_insert(0.0) += val;
            }

            let max_eng = engine_totals.values().copied().fold(0.0f64, f64::max);
            Some(max_eng.clamp(0.0, 100.0) as f32)
        }
    }

    fn collect_top_apps(&mut self, sort: StatsSort) -> Vec<AppUsageItem> {
        let now = Instant::now();
        let wall_100ns = (now - self.prev_proc_sample).as_secs_f64() * 10_000_000.0;
        self.prev_proc_sample = now;
        let denom = (wall_100ns * self.logical_cores as f64).max(1.0);

        let mut next_times: HashMap<u32, u64> = HashMap::with_capacity(192);
        let mut grouped: HashMap<String, AppUsageItem> = HashMap::with_capacity(96);

        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Vec::new();
            };

            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let pid = entry.th32ProcessID;
                    if pid != 0 && pid != 4 {
                        let end = entry
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(entry.szExeFile.len());
                        let exe = String::from_utf16_lossy(&entry.szExeFile[..end]);
                        if !exe.is_empty() {
                            if let Ok(hproc) =
                                OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
                            {
                                let mut pmc2 = PROCESS_MEMORY_COUNTERS_EX2 {
                                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
                                    ..Default::default()
                                };
                                let ram_mb = if GetProcessMemoryInfo(
                                    hproc,
                                    (&mut pmc2 as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
                                    size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
                                )
                                .is_ok()
                                {
                                    pmc2.PrivateWorkingSetSize as f32 / (1024.0 * 1024.0)
                                } else {
                                    let mut pmc_ex = PROCESS_MEMORY_COUNTERS_EX {
                                        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                                        ..Default::default()
                                    };
                                    if GetProcessMemoryInfo(
                                        hproc,
                                        (&mut pmc_ex as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                                        size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                                    )
                                    .is_ok()
                                    {
                                        pmc_ex.PrivateUsage as f32 / (1024.0 * 1024.0)
                                    } else {
                                        let mut pmc = PROCESS_MEMORY_COUNTERS {
                                            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                            ..Default::default()
                                        };
                                        if GetProcessMemoryInfo(
                                            hproc,
                                            &mut pmc,
                                            size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                                        )
                                        .is_ok()
                                        {
                                            pmc.WorkingSetSize as f32 / (1024.0 * 1024.0)
                                        } else {
                                            0.0
                                        }
                                    }
                                };

                                let mut ft_create = FILETIME::default();
                                let mut ft_exit = FILETIME::default();
                                let mut ft_kernel = FILETIME::default();
                                let mut ft_user = FILETIME::default();
                                let cpu_pct = if GetProcessTimes(
                                    hproc,
                                    &mut ft_create,
                                    &mut ft_exit,
                                    &mut ft_kernel,
                                    &mut ft_user,
                                )
                                .is_ok()
                                {
                                    let total_t =
                                        ft_to_u64(ft_kernel).saturating_add(ft_to_u64(ft_user));
                                    let pct = if let Some(&prev_t) = self.prev_proc_times.get(&pid) {
                                        let delta = total_t.saturating_sub(prev_t) as f64;
                                        ((delta / denom) * 100.0).clamp(0.0, 100.0) as f32
                                    } else {
                                        0.0
                                    };
                                    next_times.insert(pid, total_t);
                                    pct
                                } else {
                                    0.0
                                };

                                let _ = CloseHandle(hproc);

                                let app_name = friendly_exe_name(&exe);
                                let item =
                                    grouped.entry(app_name.clone()).or_insert_with(|| AppUsageItem {
                                        name: app_name,
                                        count: 0,
                                        cpu_pct: 0.0,
                                        ram_mb: 0.0,
                                    });
                                item.count += 1;
                                item.cpu_pct += cpu_pct;
                                item.ram_mb += ram_mb;
                            }
                        }
                    }

                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }

            let _ = CloseHandle(snap);
        }

        self.prev_proc_times = next_times;

        let mut list: Vec<AppUsageItem> = grouped.into_values().collect();
        match sort {
            StatsSort::Cpu => list.sort_by(|a, b| {
                b.cpu_pct
                    .total_cmp(&a.cpu_pct)
                    .then(b.ram_mb.total_cmp(&a.ram_mb))
            }),
            StatsSort::Ram => list.sort_by(|a, b| {
                b.ram_mb
                    .total_cmp(&a.ram_mb)
                    .then(b.cpu_pct.total_cmp(&a.cpu_pct))
            }),
        }
        list.truncate(6);
        list
    }
}

impl Drop for StatsCollector {
    fn drop(&mut self) {
        if self.pdh_query != 0 {
            unsafe {
                let _ = PdhCloseQuery(self.pdh_query);
            }
        }
    }
}

fn clean_hardware_name(raw: &str) -> String {
    let mut s = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(r)", "")
        .replace("(tm)", "");
    if let Some(pos) = s.find(" @ ") {
        s.truncate(pos);
    }
    let s = s
        .replace(" CPU", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    s.trim().to_string()
}

fn read_cpu_name() -> String {
    let mut buf = [0u16; 160];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .is_ok()
    };
    if !ok {
        return String::new();
    }
    let len = (size as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    let trimmed = text.trim_end_matches('\0').trim();
    clean_hardware_name(trimmed)
}

fn read_active_gpu_name() -> String {
    let mut primary = String::new();
    let mut fallback = String::new();
    for idx in 0..16u32 {
        let mut dd = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        let ok = unsafe { EnumDisplayDevicesW(PCWSTR::null(), idx, &mut dd, 0).as_bool() };
        if !ok {
            break;
        }
        let flags = dd.StateFlags;
        if flags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }
        if flags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
            continue;
        }
        let raw_end = dd
            .DeviceString
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(dd.DeviceString.len());
        let raw = String::from_utf16_lossy(&dd.DeviceString[..raw_end]);
        let name = clean_hardware_name(raw.trim());
        let lower = name.to_ascii_lowercase();
        if name.is_empty()
            || lower.contains("microsoft basic")
            || lower.contains("virtual")
            || lower.contains("parsec")
            || lower.contains("indirect")
            || lower.contains("mirror")
            || lower.contains("citrix")
        {
            continue;
        }
        if flags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0 {
            primary = name;
            break;
        }
        if fallback.is_empty() {
            fallback = name;
        }
    }
    if !primary.is_empty() {
        primary
    } else {
        fallback
    }
}

fn friendly_exe_name(exe: &str) -> String {
    let base = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    match base.to_ascii_lowercase().as_str() {
        "msedge" => "Edge".to_string(),
        "chrome" => "Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "code" => "VS Code".to_string(),
        "explorer" => "Explorer".to_string(),
        "dwm" => "Desktop Window Mgr".to_string(),
        "svchost" => "Service Host".to_string(),
        "kaze" => "Kaze".to_string(),
        "discord" => "Discord".to_string(),
        "spotify" => "Spotify".to_string(),
        "applemusic" => "Apple Music".to_string(),
        _ => {
            let mut chars = base.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => base.to_string(),
            }
        }
    }
}

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_system_times() -> (u64, u64, u64) {
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            (ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user))
        } else {
            (0, 0, 0)
        }
    }
}

fn read_memory_status() -> (f32, f32, f32) {
    unsafe {
        let mut mem = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut mem).is_ok() && mem.ullTotalPhys > 0 {
            let total_gb = mem.ullTotalPhys as f64 / 1_073_741_824.0;
            let used_gb =
                mem.ullTotalPhys.saturating_sub(mem.ullAvailPhys) as f64 / 1_073_741_824.0;
            (mem.dwMemoryLoad as f32, used_gb as f32, total_gb as f32)
        } else {
            (0.0, 0.0, 0.0)
        }
    }
}

// --- On-Demand Speed Test (TCP Ping + WinINet HTTPS Download & Upload) ---

type InternetOpenWFn =
    unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> *mut c_void;
type InternetOpenUrlWFn =
    unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32, u32, usize) -> *mut c_void;
type InternetReadFileFn =
    unsafe extern "system" fn(*mut c_void, *mut u8, u32, *mut u32) -> BOOL;
type InternetConnectWFn = unsafe extern "system" fn(
    *mut c_void,
    PCWSTR,
    u16,
    PCWSTR,
    PCWSTR,
    u32,
    u32,
    usize,
) -> *mut c_void;
type HttpOpenRequestWFn = unsafe extern "system" fn(
    *mut c_void,
    PCWSTR,
    PCWSTR,
    PCWSTR,
    PCWSTR,
    *const PCWSTR,
    u32,
    usize,
) -> *mut c_void;
type HttpSendRequestWFn =
    unsafe extern "system" fn(*mut c_void, PCWSTR, u32, *const u8, u32) -> BOOL;
type HttpSendRequestExWFn =
    unsafe extern "system" fn(*mut c_void, *const InternetBuffersW, *mut c_void, u32, usize) -> BOOL;
type InternetWriteFileFn =
    unsafe extern "system" fn(*mut c_void, *const u8, u32, *mut u32) -> BOOL;
type HttpEndRequestWFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u32, usize) -> BOOL;
type InternetCloseHandleFn = unsafe extern "system" fn(*mut c_void) -> BOOL;

#[repr(C)]
struct InternetBuffersW {
    dw_struct_size: u32,
    next: *mut c_void,
    lpcsz_header: PCWSTR,
    dw_headers_length: u32,
    dw_headers_total: u32,
    lpv_buffer: *mut c_void,
    dw_buffer_length: u32,
    dw_buffer_total: u32,
    dw_offset_low: u32,
    dw_offset_high: u32,
}

const INTERNET_FLAG_RELOAD: u32 = 0x8000_0000;
const INTERNET_FLAG_SECURE: u32 = 0x0080_0000;
const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x0400_0000;
const INTERNET_SERVICE_HTTP: u32 = 3;

pub struct SpeedTestHandle {
    pub state: Arc<Mutex<SpeedTestState>>,
    cancel: Arc<AtomicBool>,
}

impl SpeedTestHandle {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(SpeedTestState::default())),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_running(&self) -> bool {
        self.state.lock().map(|s| s.running).unwrap_or(false)
    }

    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Ok(mut s) = self.state.lock() {
            s.running = false;
            if matches!(
                s.phase,
                SpeedTestPhase::Ping | SpeedTestPhase::Download | SpeedTestPhase::Upload
            ) {
                s.phase = SpeedTestPhase::Idle;
                s.progress = 0.0;
            }
        }
    }

    pub fn start(&self) {
        if self.is_running() {
            return;
        }
        self.cancel.store(false, Ordering::Relaxed);
        if let Ok(mut s) = self.state.lock() {
            *s = SpeedTestState {
                running: true,
                phase: SpeedTestPhase::Ping,
                progress: 0.05,
                ping_ms: None,
                download_mbps: None,
                upload_mbps: None,
            };
        }

        let state_arc = Arc::clone(&self.state);
        let cancel = Arc::clone(&self.cancel);

        std::thread::spawn(move || {
            run_speed_test(&state_arc, &cancel);
        });
    }
}

fn run_speed_test(state: &Arc<Mutex<SpeedTestState>>, cancel: &Arc<AtomicBool>) {
    // 1. Ping (TCP connect RTT to 1.1.1.1:443 / fallback 8.8.8.8:443)
    let mut rtts = Vec::with_capacity(3);
    let targets: [SocketAddr; 2] = [
        "1.1.1.1:443".parse().unwrap(),
        "8.8.8.8:443".parse().unwrap(),
    ];
    for i in 0..3 {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let addr = targets[i % targets.len()];
        let t0 = Instant::now();
        if TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok() {
            rtts.push(t0.elapsed().as_secs_f32() * 1000.0);
        }
        if let Ok(mut s) = state.lock() {
            s.progress = 0.08 + (i as f32 + 1.0) * 0.04;
        }
    }

    if rtts.is_empty() {
        if let Ok(mut s) = state.lock() {
            s.running = false;
            s.phase = SpeedTestPhase::Error("No internet connection".to_string());
            s.progress = 0.0;
        }
        return;
    }
    rtts.sort_by(|a, b| a.total_cmp(b));
    let ping_ms = rtts[rtts.len() / 2];

    if let Ok(mut s) = state.lock() {
        s.ping_ms = Some(ping_ms);
        s.phase = SpeedTestPhase::Download;
        s.progress = 0.22;
    }

    // 2. Load wininet.dll for HTTPS Download & Upload
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("wininet.dll")) else {
            if let Ok(mut s) = state.lock() {
                s.running = false;
                s.phase = SpeedTestPhase::Error("WinINet unavailable".to_string());
            }
            return;
        };

        let Some(internet_open) = GetProcAddress(hmod, s!("InternetOpenW"))
            .map(|p| std::mem::transmute::<_, InternetOpenWFn>(p))
        else {
            return;
        };
        let Some(internet_open_url) = GetProcAddress(hmod, s!("InternetOpenUrlW"))
            .map(|p| std::mem::transmute::<_, InternetOpenUrlWFn>(p))
        else {
            return;
        };
        let Some(internet_read) = GetProcAddress(hmod, s!("InternetReadFile"))
            .map(|p| std::mem::transmute::<_, InternetReadFileFn>(p))
        else {
            return;
        };
        let Some(internet_connect) = GetProcAddress(hmod, s!("InternetConnectW"))
            .map(|p| std::mem::transmute::<_, InternetConnectWFn>(p))
        else {
            return;
        };
        let Some(http_open_req) = GetProcAddress(hmod, s!("HttpOpenRequestW"))
            .map(|p| std::mem::transmute::<_, HttpOpenRequestWFn>(p))
        else {
            return;
        };
        let Some(http_send_req) = GetProcAddress(hmod, s!("HttpSendRequestW"))
            .map(|p| std::mem::transmute::<_, HttpSendRequestWFn>(p))
        else {
            return;
        };
        let http_send_req_ex = GetProcAddress(hmod, s!("HttpSendRequestExW"))
            .map(|p| std::mem::transmute::<_, HttpSendRequestExWFn>(p));
        let internet_write = GetProcAddress(hmod, s!("InternetWriteFile"))
            .map(|p| std::mem::transmute::<_, InternetWriteFileFn>(p));
        let http_end_req = GetProcAddress(hmod, s!("HttpEndRequestW"))
            .map(|p| std::mem::transmute::<_, HttpEndRequestWFn>(p));
        let Some(internet_close) = GetProcAddress(hmod, s!("InternetCloseHandle"))
            .map(|p| std::mem::transmute::<_, InternetCloseHandleFn>(p))
        else {
            return;
        };

        let h_net = internet_open(
            w!("KazeSpeedTest/1.0"),
            0,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_net.is_null() {
            if let Ok(mut s) = state.lock() {
                s.running = false;
                s.phase = SpeedTestPhase::Error("Failed to open network".to_string());
            }
            return;
        }

        // Download test (10 MB payload from Cloudflare)
        let url = w!("https://speed.cloudflare.com/__down?bytes=10000000");
        let h_url = internet_open_url(
            h_net,
            url,
            PCWSTR::null(),
            0,
            INTERNET_FLAG_RELOAD | INTERNET_FLAG_SECURE | INTERNET_FLAG_NO_CACHE_WRITE,
            0,
        );

        if h_url.is_null() {
            let _ = internet_close(h_net);
            if let Ok(mut s) = state.lock() {
                s.running = false;
                s.phase = SpeedTestPhase::Error("Download endpoint unreachable".to_string());
            }
            return;
        }

        let mut buf = vec![0u8; 65536];
        let mut total_bytes: u64 = 0;
        let dl_start = Instant::now();

        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = internet_close(h_url);
                let _ = internet_close(h_net);
                return;
            }
            let mut read = 0u32;
            let ok = internet_read(h_url, buf.as_mut_ptr(), buf.len() as u32, &mut read).as_bool();
            if !ok || read == 0 {
                break;
            }
            total_bytes += read as u64;
            let elapsed = dl_start.elapsed().as_secs_f64();
            if elapsed > 0.05 {
                let mbps = ((total_bytes as f64 * 8.0) / elapsed / 1_000_000.0) as f32;
                let frac = (total_bytes as f32 / 10_000_000.0).clamp(0.0, 1.0);
                if let Ok(mut s) = state.lock() {
                    s.download_mbps = Some(mbps);
                    s.progress = 0.22 + frac * 0.43;
                }
            }
            if elapsed >= 6.0 {
                break;
            }
        }
        let _ = internet_close(h_url);

        if cancel.load(Ordering::Relaxed) {
            let _ = internet_close(h_net);
            return;
        }

        // Upload test (2 MB payload to Cloudflare)
        if let Ok(mut s) = state.lock() {
            s.phase = SpeedTestPhase::Upload;
            s.progress = 0.68;
        }

        let h_conn = internet_connect(
            h_net,
            w!("speed.cloudflare.com"),
            443,
            PCWSTR::null(),
            PCWSTR::null(),
            INTERNET_SERVICE_HTTP,
            0,
            0,
        );
        if !h_conn.is_null() {
            let h_req = http_open_req(
                h_conn,
                w!("POST"),
                w!("/__up"),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                INTERNET_FLAG_RELOAD | INTERNET_FLAG_SECURE | INTERNET_FLAG_NO_CACHE_WRITE,
                0,
            );
            if !h_req.is_null() {
                const TOTAL_UP: usize = 2 * 1024 * 1024;
                let chunk = vec![0x41u8; 65536];
                let headers = w!("Content-Type: application/octet-stream\r\n");
                let mut upload_ok = false;

                if let (Some(send_ex), Some(write_fn), Some(end_req)) =
                    (http_send_req_ex, internet_write, http_end_req)
                {
                    let ib = InternetBuffersW {
                        dw_struct_size: size_of::<InternetBuffersW>() as u32,
                        next: std::ptr::null_mut(),
                        lpcsz_header: headers,
                        dw_headers_length: u32::MAX,
                        dw_headers_total: u32::MAX,
                        lpv_buffer: std::ptr::null_mut(),
                        dw_buffer_length: 0,
                        dw_buffer_total: TOTAL_UP as u32,
                        dw_offset_low: 0,
                        dw_offset_high: 0,
                    };
                    if send_ex(h_req, &ib, std::ptr::null_mut(), 0, 0).as_bool() {
                        let up_start = Instant::now();
                        let mut sent_total: usize = 0;
                        let mut write_err = false;
                        while sent_total < TOTAL_UP {
                            if cancel.load(Ordering::Relaxed) {
                                write_err = true;
                                break;
                            }
                            let to_send = (TOTAL_UP - sent_total).min(chunk.len()) as u32;
                            let mut written = 0u32;
                            if !write_fn(h_req, chunk.as_ptr(), to_send, &mut written).as_bool()
                                || written == 0
                            {
                                write_err = true;
                                break;
                            }
                            sent_total += written as usize;
                            let elapsed = up_start.elapsed().as_secs_f64();
                            if elapsed > 0.04 {
                                let up_mbps =
                                    ((sent_total as f64 * 8.0) / elapsed / 1_000_000.0) as f32;
                                let frac = (sent_total as f32 / TOTAL_UP as f32).clamp(0.0, 1.0);
                                if let Ok(mut s) = state.lock() {
                                    s.upload_mbps = Some(up_mbps);
                                    s.progress = 0.68 + frac * 0.30;
                                }
                            }
                        }
                        if !write_err && end_req(h_req, std::ptr::null_mut(), 0, 0).as_bool() {
                            let elapsed = up_start.elapsed().as_secs_f64().max(0.01);
                            let up_mbps =
                                ((sent_total as f64 * 8.0) / elapsed / 1_000_000.0) as f32;
                            if let Ok(mut s) = state.lock() {
                                s.upload_mbps = Some(up_mbps);
                            }
                            upload_ok = true;
                        }
                    }
                } else {
                    let payload = vec![0x41u8; TOTAL_UP];
                    let up_start = Instant::now();
                    if http_send_req(
                        h_req,
                        headers,
                        u32::MAX,
                        payload.as_ptr(),
                        payload.len() as u32,
                    )
                    .as_bool()
                        && !cancel.load(Ordering::Relaxed)
                    {
                        let up_elapsed = up_start.elapsed().as_secs_f64().max(0.01);
                        let up_mbps =
                            ((payload.len() as f64 * 8.0) / up_elapsed / 1_000_000.0) as f32;
                        if let Ok(mut s) = state.lock() {
                            s.upload_mbps = Some(up_mbps);
                        }
                        upload_ok = true;
                    }
                }
                let _ = internet_close(h_req);
                if !upload_ok && cancel.load(Ordering::Relaxed) {
                    let _ = internet_close(h_conn);
                    let _ = internet_close(h_net);
                    return;
                }
            }
            let _ = internet_close(h_conn);
        }

        let _ = internet_close(h_net);

        if let Ok(mut s) = state.lock() {
            s.running = false;
            if s.download_mbps.is_none() && s.upload_mbps.is_none() {
                s.phase = SpeedTestPhase::Error("Transfer failed".to_string());
                s.progress = 0.0;
            } else {
                s.phase = SpeedTestPhase::Done;
                s.progress = 1.0;
            }
        }
    }
}
