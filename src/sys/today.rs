use crate::config::AppConfig;
use crate::sys::lyrics::url_encode;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{BOOL, FreeLibrary, SYSTEMTIME};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{s, w, PCWSTR};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WeatherInfo {
    pub city: String,
    pub temp_c: Option<f32>,
    pub feels_like_c: Option<f32>,
    pub wind_kmh: Option<f32>,
    pub wmo_code: u16,
    pub condition: String,
    #[serde(skip)]
    pub loading: bool,
    #[serde(skip)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TodoItem {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CitySuggestion {
    pub name: String,
    pub admin1: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

impl CitySuggestion {
    pub fn subtitle(&self) -> String {
        let mut parts = Vec::with_capacity(2);
        let admin = self.admin1.trim();
        let country = self.country.trim();
        if !admin.is_empty() && !admin.eq_ignore_ascii_case(self.name.trim()) {
            parts.push(admin);
        }
        if !country.is_empty() && !country.eq_ignore_ascii_case(admin) {
            parts.push(country);
        }
        parts.join(", ")
    }

    pub fn display_label(&self) -> String {
        let sub = self.subtitle();
        if sub.is_empty() {
            self.name.clone()
        } else {
            format!("{}, {}", self.name, sub)
        }
    }

    pub fn coords_label(&self) -> String {
        let ns = if self.lat >= 0.0 { "N" } else { "S" };
        let ew = if self.lon >= 0.0 { "E" } else { "W" };
        format!("{:.2}°{}, {:.2}°{}", self.lat.abs(), ns, self.lon.abs(), ew)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WeatherSource {
    Disabled,
    Unconfigured,
    Manual { city: String },
    ManualCoords { city: String, lat: f64, lon: f64 },
    AutoIp,
}

impl WeatherSource {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self::from_parts_with_coords(
            cfg.weather_enabled,
            cfg.weather_auto_location,
            &cfg.weather_city,
            cfg.weather_lat,
            cfg.weather_lon,
        )
    }

    #[allow(dead_code)]
    pub fn from_parts(enabled: bool, auto_location: bool, city: &str) -> Self {
        Self::from_parts_with_coords(enabled, auto_location, city, None, None)
    }

    pub fn from_parts_with_coords(
        enabled: bool,
        auto_location: bool,
        city: &str,
        lat: Option<f64>,
        lon: Option<f64>,
    ) -> Self {
        if !enabled {
            Self::Disabled
        } else if auto_location {
            Self::AutoIp
        } else {
            let trimmed = city.trim();
            if trimmed.is_empty() {
                Self::Unconfigured
            } else if let (Some(lat), Some(lon)) = (lat, lon) {
                if lat.is_finite() && lon.is_finite() {
                    Self::ManualCoords {
                        city: trimmed.to_string(),
                        lat,
                        lon,
                    }
                } else {
                    Self::Manual {
                        city: trimmed.to_string(),
                    }
                }
            } else {
                Self::Manual {
                    city: trimmed.to_string(),
                }
            }
        }
    }

    pub fn cache_key(&self) -> String {
        match self {
            Self::Disabled => String::new(),
            Self::Unconfigured => String::new(),
            Self::Manual { city } => format!("manual:{}", city.to_ascii_lowercase()),
            Self::ManualCoords { lat, lon, .. } => format!("coords:{:.3},{:.3}", lat, lon),
            Self::AutoIp => "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WeatherFetchOutcome {
    pub info: WeatherInfo,
    pub source_key: String,
    pub resolved_coords: Option<(String, f64, f64)>,
    pub fetched_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TodaySnapshot {
    pub todos: Vec<TodoItem>,
    pub temp_unit_f: bool,
    pub weather: WeatherInfo,
    #[serde(default)]
    pub last_fetched_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedToday {
    todos: Vec<TodoItem>,
    next_id: u64,
    temp_unit_f: bool,
    weather: WeatherInfo,
    #[serde(default)]
    cached_source_key: String,
    #[serde(default)]
    cached_city_name: String,
    #[serde(default)]
    cached_lat: Option<f64>,
    #[serde(default)]
    cached_lon: Option<f64>,
    #[serde(default)]
    last_fetched_unix: u64,
}

pub struct TodayStore {
    pub todos: Vec<TodoItem>,
    next_id: u64,
    pub temp_unit_f: bool,
    pub weather: WeatherInfo,
    pub cached_source_key: String,
    pub cached_city_name: String,
    pub cached_lat: Option<f64>,
    pub cached_lon: Option<f64>,
    pub last_fetched_unix: u64,
}

impl TodayStore {
    pub fn load() -> Self {
        let Some(path) = today_path() else {
            return Self {
                todos: Vec::new(),
                next_id: 1,
                temp_unit_f: false,
                weather: WeatherInfo::default(),
                cached_source_key: String::new(),
                cached_city_name: String::new(),
                cached_lat: None,
                cached_lon: None,
                last_fetched_unix: 0,
            };
        };
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(p) = serde_json::from_str::<PersistedToday>(&raw) {
                let max_id = p.todos.iter().map(|t| t.id).max().unwrap_or(0);
                return Self {
                    todos: p.todos,
                    next_id: p.next_id.max(max_id + 1),
                    temp_unit_f: p.temp_unit_f,
                    weather: p.weather,
                    cached_source_key: p.cached_source_key,
                    cached_city_name: p.cached_city_name,
                    cached_lat: p.cached_lat,
                    cached_lon: p.cached_lon,
                    last_fetched_unix: p.last_fetched_unix,
                };
            }
        }
        Self {
            todos: Vec::new(),
            next_id: 1,
            temp_unit_f: false,
            weather: WeatherInfo::default(),
            cached_source_key: String::new(),
            cached_city_name: String::new(),
            cached_lat: None,
            cached_lon: None,
            last_fetched_unix: 0,
        }
    }

    pub fn snapshot(&self) -> TodaySnapshot {
        TodaySnapshot {
            todos: self.todos.clone(),
            temp_unit_f: self.temp_unit_f,
            weather: self.weather.clone(),
            last_fetched_unix: self.last_fetched_unix,
        }
    }

    pub fn cached_coords_for(&self, source_key: &str) -> Option<(String, f64, f64)> {
        if source_key.is_empty() || self.cached_source_key != source_key {
            return None;
        }
        match (self.cached_lat, self.cached_lon) {
            (Some(lat), Some(lon)) if !self.cached_city_name.is_empty() => {
                Some((self.cached_city_name.clone(), lat, lon))
            }
            _ => None,
        }
    }

    pub fn is_weather_fresh(&self, source_key: &str) -> bool {
        if source_key.is_empty() || self.cached_source_key != source_key {
            return false;
        }
        if self.weather.temp_c.is_none() || self.last_fetched_unix == 0 {
            return false;
        }
        now_unix().saturating_sub(self.last_fetched_unix) < 1800
    }

    pub fn clear_weather(&mut self) {
        self.weather = WeatherInfo::default();
        self.cached_source_key.clear();
        self.cached_city_name.clear();
        self.cached_lat = None;
        self.cached_lon = None;
        self.last_fetched_unix = 0;
        self.save();
    }

    pub fn save(&self) {
        let Some(path) = today_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let data = PersistedToday {
            todos: self.todos.clone(),
            next_id: self.next_id,
            temp_unit_f: self.temp_unit_f,
            weather: self.weather.clone(),
            cached_source_key: self.cached_source_key.clone(),
            cached_city_name: self.cached_city_name.clone(),
            cached_lat: self.cached_lat,
            cached_lon: self.cached_lon,
            last_fetched_unix: self.last_fetched_unix,
        };
        if let Ok(json) = serde_json::to_string_pretty(&data) {
            let _ = fs::write(path, json);
        }
    }

    pub fn add_todo(&mut self, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.todos.insert(
            0,
            TodoItem {
                id,
                text: trimmed.to_string(),
                done: false,
            },
        );
        self.save();
    }

    pub fn toggle_todo(&mut self, id: u64) {
        if let Some(item) = self.todos.iter_mut().find(|t| t.id == id) {
            item.done = !item.done;
            self.save();
        }
    }

    pub fn delete_todo(&mut self, id: u64) {
        self.todos.retain(|t| t.id != id);
        self.save();
    }

    pub fn clear_done(&mut self) {
        self.todos.retain(|t| !t.done);
        self.save();
    }

    pub fn toggle_unit(&mut self) {
        self.temp_unit_f = !self.temp_unit_f;
        self.save();
    }
}

fn today_path() -> Option<PathBuf> {
    crate::config::app_data_dir().map(|dir| dir.join("today.json"))
}

// --- Local Clock & Weekly Calendar ---

#[derive(Debug, Clone)]
pub struct WeekDayItem {
    pub dow_short: &'static str,
    pub day_num: u16,
    pub is_today: bool,
}

#[derive(Debug, Clone)]
pub struct LocalCalendarInfo {
    pub time_str: String,
    pub am_pm: &'static str,
    pub date_str: String,
    pub month_year: String,
    pub week_days: Vec<WeekDayItem>,
}

pub fn read_compact_time() -> String {
    let st: SYSTEMTIME = unsafe { GetLocalTime() };
    let hour12 = match st.wHour % 12 {
        0 => 12,
        h => h,
    };
    format!("{}:{:02}", hour12, st.wMinute)
}

pub fn read_local_calendar() -> LocalCalendarInfo {
    let st: SYSTEMTIME = unsafe { GetLocalTime() };

    let hour24 = st.wHour;
    let am_pm = if hour24 >= 12 { "PM" } else { "AM" };
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };
    let time_str = format!("{}:{:02}", hour12, st.wMinute);

    let dow_name = match st.wDayOfWeek {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    };
    let month_short = match st.wMonth {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    let month_full = match st.wMonth {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    };

    let date_str = format!("{}, {} {}", dow_name, month_short, st.wDay);
    let month_year = format!("{} {}", month_full, st.wYear);

    // Build Monday..Sunday week containing today
    // wDayOfWeek: 0=Sun, 1=Mon, ..., 6=Sat -> Monday-based offset 0..=6
    let mon_offset: i32 = if st.wDayOfWeek == 0 {
        6
    } else {
        st.wDayOfWeek as i32 - 1
    };
    let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mut week_days = Vec::with_capacity(7);
    for (i, label) in labels.iter().enumerate() {
        let delta = i as i32 - mon_offset;
        let (_y, _m, d) = add_days(st.wYear as i32, st.wMonth as i32, st.wDay as i32, delta);
        week_days.push(WeekDayItem {
            dow_short: label,
            day_num: d as u16,
            is_today: delta == 0,
        });
    }

    LocalCalendarInfo {
        time_str,
        am_pm,
        date_str,
        month_year,
        week_days,
    }
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

fn add_days(mut y: i32, mut m: i32, mut d: i32, delta: i32) -> (i32, i32, i32) {
    d += delta;
    while d > days_in_month(y, m) {
        d -= days_in_month(y, m);
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    while d < 1 {
        m -= 1;
        if m < 1 {
            m = 12;
            y -= 1;
        }
        d += days_in_month(y, m);
    }
    (y, m, d)
}

// --- Live Weather via WinINet (HTTPS-only) + Open-Meteo ---

type InternetOpenWFn =
    unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> *mut c_void;
type InternetOpenUrlWFn =
    unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32, u32, usize) -> *mut c_void;
type InternetReadFileFn =
    unsafe extern "system" fn(*mut c_void, *mut u8, u32, *mut u32) -> BOOL;
type InternetCloseHandleFn = unsafe extern "system" fn(*mut c_void) -> BOOL;
type InternetSetOptionWFn =
    unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32) -> BOOL;
type HttpQueryInfoWFn =
    unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut u32, *mut u32) -> BOOL;

const INTERNET_FLAG_RELOAD: u32 = 0x8000_0000;
const INTERNET_FLAG_SECURE: u32 = 0x0080_0000;
const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x0400_0000;
const INTERNET_OPTION_CONNECT_TIMEOUT: u32 = 2;
const INTERNET_OPTION_RECEIVE_TIMEOUT: u32 = 6;
const HTTP_QUERY_STATUS_CODE: u32 = 19;
const HTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats a Unix timestamp as a compact relative label for the weather card footer.
pub fn format_last_updated(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return String::new();
    }
    let elapsed = now_unix().saturating_sub(unix_secs);
    if elapsed < 60 {
        "Just now".to_string()
    } else if elapsed < 3600 {
        format!("{}m ago", elapsed / 60)
    } else if elapsed < 86_400 {
        format!("{}h ago", elapsed / 3600)
    } else {
        format!("{}d ago", elapsed / 86_400)
    }
}

pub(crate) enum HttpGetOutcome {
    Ok(String),
    NotFound,
    TransientError,
}

pub(crate) enum HttpGetBytesOutcome {
    Ok(Vec<u8>),
    NotFound,
    TransientError,
}

/// Fetches a UTF-8 response body exclusively over HTTPS (`https://`) using Windows WinINet.
/// Any non-HTTPS URL is rejected before opening a network handle.
pub(crate) fn https_get_string(url: &str) -> Option<String> {
    match https_get_outcome(url) {
        HttpGetOutcome::Ok(body) => Some(body),
        HttpGetOutcome::NotFound | HttpGetOutcome::TransientError => None,
    }
}

/// Fetches a UTF-8 response body over HTTPS while distinguishing 404/non-2xx misses from
/// network/timeout/rate-limit (`429`/`5xx`) transient failures.
pub(crate) fn https_get_outcome(url: &str) -> HttpGetOutcome {
    match https_get_bytes(url, None, 2 * 1024 * 1024, 8_000) {
        HttpGetBytesOutcome::Ok(body) => match String::from_utf8(body) {
            Ok(body) => HttpGetOutcome::Ok(body),
            Err(_) => HttpGetOutcome::NotFound,
        },
        HttpGetBytesOutcome::NotFound => HttpGetOutcome::NotFound,
        HttpGetBytesOutcome::TransientError => HttpGetOutcome::TransientError,
    }
}

/// Fetches a bounded HTTPS response as bytes, optionally sending additional request headers.
pub(crate) fn https_get_bytes(
    url: &str,
    headers: Option<&str>,
    max_bytes: usize,
    receive_timeout_ms: u32,
) -> HttpGetBytesOutcome {
    if !url.starts_with("https://") {
        return HttpGetBytesOutcome::NotFound;
    }
    let wide_url: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    let wide_headers = headers.map(|value| value.encode_utf16().chain(Some(0)).collect::<Vec<_>>());
    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("wininet.dll")) else {
            return HttpGetBytesOutcome::TransientError;
        };
        let res = (|| {
            let Some(p_open) = GetProcAddress(hmod, s!("InternetOpenW")) else {
                return HttpGetBytesOutcome::TransientError;
            };
            let Some(p_open_url) = GetProcAddress(hmod, s!("InternetOpenUrlW")) else {
                return HttpGetBytesOutcome::TransientError;
            };
            let Some(p_read) = GetProcAddress(hmod, s!("InternetReadFile")) else {
                return HttpGetBytesOutcome::TransientError;
            };
            let Some(p_close) = GetProcAddress(hmod, s!("InternetCloseHandle")) else {
                return HttpGetBytesOutcome::TransientError;
            };
            let internet_open: InternetOpenWFn = std::mem::transmute(p_open);
            let internet_open_url: InternetOpenUrlWFn = std::mem::transmute(p_open_url);
            let internet_read: InternetReadFileFn = std::mem::transmute(p_read);
            let internet_close: InternetCloseHandleFn = std::mem::transmute(p_close);
            let internet_set_option: Option<InternetSetOptionWFn> = GetProcAddress(hmod, s!("InternetSetOptionW"))
                .map(|p| std::mem::transmute(p));
            let http_query_info: Option<HttpQueryInfoWFn> =
                GetProcAddress(hmod, s!("HttpQueryInfoW")).map(|p| std::mem::transmute(p));

            let h_net = internet_open(w!("Kaze/0.1 (Windows)"), 0, PCWSTR::null(), PCWSTR::null(), 0);
            if h_net.is_null() {
                return HttpGetBytesOutcome::TransientError;
            }
            if let Some(set_opt) = internet_set_option {
                let connect_ms: u32 = 5000;
                let _ = set_opt(
                    h_net,
                    INTERNET_OPTION_CONNECT_TIMEOUT,
                    (&connect_ms as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
                let _ = set_opt(
                    h_net,
                    INTERNET_OPTION_RECEIVE_TIMEOUT,
                    (&receive_timeout_ms as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
            }

            let flags = INTERNET_FLAG_RELOAD | INTERNET_FLAG_SECURE | INTERNET_FLAG_NO_CACHE_WRITE;
            let (header_ptr, header_len) = wide_headers.as_ref().map_or(
                (PCWSTR::null(), 0),
                |value| {
                    (
                        PCWSTR(value.as_ptr()),
                        value.len().saturating_sub(1) as u32,
                    )
                },
            );
            let h_url = internet_open_url(
                h_net,
                PCWSTR(wide_url.as_ptr()),
                header_ptr,
                header_len,
                flags,
                0,
            );
            if h_url.is_null() {
                let _ = internet_close(h_net);
                return HttpGetBytesOutcome::TransientError;
            }

            if let Some(query_info) = http_query_info {
                let mut status: u32 = 0;
                let mut len = std::mem::size_of::<u32>() as u32;
                if query_info(
                    h_url,
                    HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER,
                    (&mut status as *mut u32).cast(),
                    &mut len,
                    std::ptr::null_mut(),
                )
                .as_bool()
                    && !(200..300).contains(&status)
                {
                    let _ = internet_close(h_url);
                    let _ = internet_close(h_net);
                    return if status == 408 || status == 429 || status >= 500 {
                        HttpGetBytesOutcome::TransientError
                    } else {
                        HttpGetBytesOutcome::NotFound
                    };
                }
            }

            let mut out = Vec::with_capacity(8192);
            let mut buf = [0u8; 4096];
            let mut read_ok = true;
            loop {
                let mut read = 0u32;
                let ok = internet_read(h_url, buf.as_mut_ptr(), buf.len() as u32, &mut read).as_bool();
                if !ok {
                    read_ok = false;
                    break;
                }
                if read == 0 {
                    break;
                }
                if out.len().saturating_add(read as usize) > max_bytes {
                    let _ = internet_close(h_url);
                    let _ = internet_close(h_net);
                    return HttpGetBytesOutcome::TransientError;
                }
                out.extend_from_slice(&buf[..read as usize]);
            }
            let _ = internet_close(h_url);
            let _ = internet_close(h_net);
            if !read_ok {
                return HttpGetBytesOutcome::TransientError;
            }
            HttpGetBytesOutcome::Ok(out)
        })();
        let _ = FreeLibrary(hmod);
        res
    }
}

pub fn search_cities(query: &str) -> Result<Vec<CitySuggestion>, String> {
    let trimmed = query.trim();
    if trimmed.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let geo_url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=8&language=en&format=json",
        url_encode(trimmed)
    );
    let raw = https_get_string(&geo_url).ok_or_else(|| "City search failed".to_string())?;
    parse_city_search_results(&raw)
}

fn parse_city_search_results(raw: &str) -> Result<Vec<CitySuggestion>, String> {
    let v: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| "Invalid city response".to_string())?;
    let Some(arr) = v["results"].as_array() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(arr.len().min(8));
    for item in arr {
        let Some(name) = item["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let (Some(lat), Some(lon)) = (item["latitude"].as_f64(), item["longitude"].as_f64()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() {
            continue;
        }
        let admin1 = item["admin1"]
            .as_str()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let country = item["country"]
            .as_str()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        out.push(CitySuggestion {
            name: name.to_string(),
            admin1,
            country,
            lat,
            lon,
        });
    }
    Ok(out)
}

pub fn fetch_live_weather(
    source: &WeatherSource,
    cached_coords: Option<(String, f64, f64)>,
) -> Result<WeatherFetchOutcome, String> {
    let source_key = source.cache_key();
    let (city, lat, lon, resolved_coords) = match source {
        WeatherSource::Disabled => return Err("Weather disabled".to_string()),
        WeatherSource::Unconfigured => return Err("No location set".to_string()),
        WeatherSource::ManualCoords { city, lat, lon } => {
            let short = city
                .split(',')
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(city.as_str())
                .to_string();
            (short.clone(), *lat, *lon, Some((short, *lat, *lon)))
        }
        WeatherSource::Manual { city } => {
            if let Some((cached_city, clat, clon)) = cached_coords {
                (cached_city.clone(), clat, clon, Some((cached_city, clat, clon)))
            } else {
                let geo_url = format!(
                    "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=en&format=json",
                    url_encode(city)
                );
                let raw = https_get_string(&geo_url)
                    .ok_or_else(|| "City lookup failed".to_string())?;
                let v: serde_json::Value = serde_json::from_str(&raw)
                    .map_err(|_| "Invalid city response".to_string())?;
                let first = v["results"]
                    .as_array()
                    .and_then(|arr| arr.first())
                    .ok_or_else(|| "City not found".to_string())?;
                let lat = first["latitude"]
                    .as_f64()
                    .ok_or_else(|| "City coordinates missing".to_string())?;
                let lon = first["longitude"]
                    .as_f64()
                    .ok_or_else(|| "City coordinates missing".to_string())?;
                let resolved_name = first["name"]
                    .as_str()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(city)
                    .to_string();
                let coords = (resolved_name.clone(), lat, lon);
                (resolved_name, lat, lon, Some(coords))
            }
        }
        WeatherSource::AutoIp => {
            let raw = https_get_string("https://ipwho.is/")
                .ok_or_else(|| "Location lookup failed".to_string())?;
            let v: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|_| "Location lookup failed".to_string())?;
            if v["success"].as_bool() == Some(false) {
                return Err("Location lookup failed".to_string());
            }
            let lat = v["latitude"]
                .as_f64()
                .ok_or_else(|| "Location lookup failed".to_string())?;
            let lon = v["longitude"]
                .as_f64()
                .ok_or_else(|| "Location lookup failed".to_string())?;
            let city = v["city"]
                .as_str()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("Local")
                .to_string();
            (city, lat, lon, None)
        }
    };

    // Query Open-Meteo current weather exclusively over HTTPS
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
        lat, lon
    );
    let raw = https_get_string(&url).ok_or_else(|| "Weather fetch failed".to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| "Invalid weather response".to_string())?;
    let cur = &v["current"];

    let temp_c = cur["temperature_2m"].as_f64().map(|x| x as f32);
    let feels_like_c = cur["apparent_temperature"].as_f64().map(|x| x as f32);
    let wind_kmh = cur["wind_speed_10m"].as_f64().map(|x| x as f32);
    let wmo_code = cur["weather_code"].as_u64().unwrap_or(0) as u16;

    if temp_c.is_none() {
        return Err("Weather data missing".to_string());
    }

    Ok(WeatherFetchOutcome {
        info: WeatherInfo {
            city,
            temp_c,
            feels_like_c,
            wind_kmh,
            wmo_code,
            condition: wmo_description(wmo_code).to_string(),
            loading: false,
            error: None,
        },
        source_key,
        resolved_coords,
        fetched_unix: now_unix(),
    })
}

fn wmo_description(code: u16) -> &'static str {
    match code {
        0 => "Clear",
        1 | 2 => "Partly Cloudy",
        3 => "Overcast",
        45 | 48 => "Foggy",
        51 | 53 | 55 | 56 | 57 => "Drizzle",
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => "Rain",
        71 | 73 | 75 | 77 | 85 | 86 => "Snow",
        95 | 96 | 99 => "Thunderstorm",
        _ => "Cloudy",
    }
}

pub fn is_christmas_date(month: u16, day: u16) -> bool {
    month == 12 && (22..=25).contains(&day)
}

pub fn is_christmas_window() -> bool {
    unsafe {
        let st = GetLocalTime();
        is_christmas_date(st.wMonth, st.wDay)
    }
}

#[cfg(test)]
mod tests {
    use super::{https_get_string, parse_city_search_results, WeatherSource};

    #[test]
    fn parses_duplicate_city_names_with_region_country_and_coords() {
        let json = r#"{
            "results": [
                {"name": "Springfield", "admin1": "Illinois", "country": "United States", "latitude": 39.8017, "longitude": -89.6436},
                {"name": "Springfield", "admin1": "Missouri", "country": "United States", "latitude": 37.2153, "longitude": -93.2982},
                {"name": "Singapore", "admin1": "Singapore", "country": "Singapore", "latitude": 1.2897, "longitude": 103.8501}
            ]
        }"#;
        let list = parse_city_search_results(json).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].display_label(), "Springfield, Illinois, United States");
        assert_eq!(list[1].display_label(), "Springfield, Missouri, United States");
        assert_eq!(list[0].coords_label(), "39.80°N, 89.64°W");
        assert_eq!(list[2].display_label(), "Singapore");
        assert_eq!(list[2].subtitle(), "");

        // Coordinates distinguish identical city names in cache keys.
        let s1 = WeatherSource::from_parts_with_coords(true, false, &list[0].display_label(), Some(list[0].lat), Some(list[0].lon));
        let s2 = WeatherSource::from_parts_with_coords(true, false, &list[1].display_label(), Some(list[1].lat), Some(list[1].lon));
        assert_ne!(s1.cache_key(), s2.cache_key());
    }

    #[test]
    fn rejects_insecure_http_urls() {
        assert_eq!(https_get_string("http://ip-api.com/json/"), None);
        assert_eq!(https_get_string("http://example.com"), None);
        assert_eq!(https_get_string("file:///C:/test.txt"), None);
        assert_eq!(https_get_string(""), None);
    }

    #[test]
    fn weather_source_respects_disabled_auto_and_manual_city() {
        assert_eq!(
            WeatherSource::from_parts(false, true, "Tokyo"),
            WeatherSource::Disabled
        );
        assert_eq!(
            WeatherSource::from_parts(true, false, "   "),
            WeatherSource::Unconfigured
        );
        assert_eq!(
            WeatherSource::from_parts(true, false, "  London "),
            WeatherSource::Manual {
                city: "London".to_string()
            }
        );
        assert_eq!(
            WeatherSource::from_parts(true, true, "London"),
            WeatherSource::AutoIp
        );
    }

    #[test]
    fn christmas_window_matches_dec_22_through_25_only() {
        assert!(!super::is_christmas_date(12, 21));
        assert!(super::is_christmas_date(12, 22));
        assert!(super::is_christmas_date(12, 23));
        assert!(super::is_christmas_date(12, 24));
        assert!(super::is_christmas_date(12, 25));
        assert!(!super::is_christmas_date(12, 26));
        assert!(!super::is_christmas_date(1, 22));
        assert!(!super::is_christmas_date(11, 25));
    }
}
