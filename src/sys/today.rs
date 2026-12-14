use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use windows::Win32::Foundation::{BOOL, SYSTEMTIME};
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TodaySnapshot {
    pub todos: Vec<TodoItem>,
    pub temp_unit_f: bool,
    pub weather: WeatherInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedToday {
    todos: Vec<TodoItem>,
    next_id: u64,
    temp_unit_f: bool,
    weather: WeatherInfo,
}

pub struct TodayStore {
    pub todos: Vec<TodoItem>,
    next_id: u64,
    pub temp_unit_f: bool,
    pub weather: WeatherInfo,
}

impl TodayStore {
    pub fn load() -> Self {
        let Some(path) = today_path() else {
            return Self {
                todos: Vec::new(),
                next_id: 1,
                temp_unit_f: false,
                weather: WeatherInfo::default(),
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
                };
            }
        }
        Self {
            todos: Vec::new(),
            next_id: 1,
            temp_unit_f: false,
            weather: WeatherInfo::default(),
        }
    }

    pub fn snapshot(&self) -> TodaySnapshot {
        TodaySnapshot {
            todos: self.todos.clone(),
            temp_unit_f: self.temp_unit_f,
            weather: self.weather.clone(),
        }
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
    std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("Athena").join("today.json"))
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

// --- Live Weather via WinINet + Open-Meteo ---

type InternetOpenWFn =
    unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> *mut c_void;
type InternetOpenUrlWFn =
    unsafe extern "system" fn(*mut c_void, PCWSTR, PCWSTR, u32, u32, usize) -> *mut c_void;
type InternetReadFileFn =
    unsafe extern "system" fn(*mut c_void, *mut u8, u32, *mut u32) -> BOOL;
type InternetCloseHandleFn = unsafe extern "system" fn(*mut c_void) -> BOOL;

const INTERNET_FLAG_RELOAD: u32 = 0x8000_0000;
const INTERNET_FLAG_SECURE: u32 = 0x0080_0000;
const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x0400_0000;

pub(crate) fn http_get_string(url: &str, secure: bool) -> Option<String> {
    let wide_url: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hmod = LoadLibraryW(w!("wininet.dll")).ok()?;
        let internet_open: InternetOpenWFn = std::mem::transmute(GetProcAddress(hmod, s!("InternetOpenW"))?);
        let internet_open_url: InternetOpenUrlWFn =
            std::mem::transmute(GetProcAddress(hmod, s!("InternetOpenUrlW"))?);
        let internet_read: InternetReadFileFn =
            std::mem::transmute(GetProcAddress(hmod, s!("InternetReadFile"))?);
        let internet_close: InternetCloseHandleFn =
            std::mem::transmute(GetProcAddress(hmod, s!("InternetCloseHandle"))?);

        let h_net = internet_open(w!("AthenaWeather/1.0"), 0, PCWSTR::null(), PCWSTR::null(), 0);
        if h_net.is_null() {
            return None;
        }
        let mut flags = INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_CACHE_WRITE;
        if secure {
            flags |= INTERNET_FLAG_SECURE;
        }
        let h_url = internet_open_url(h_net, PCWSTR(wide_url.as_ptr()), PCWSTR::null(), 0, flags, 0);
        if h_url.is_null() {
            let _ = internet_close(h_net);
            return None;
        }

        let mut out = Vec::with_capacity(8192);
        let mut buf = [0u8; 4096];
        loop {
            let mut read = 0u32;
            let ok = internet_read(h_url, buf.as_mut_ptr(), buf.len() as u32, &mut read).as_bool();
            if !ok || read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 2 * 1024 * 1024 {
                break;
            }
        }
        let _ = internet_close(h_url);
        let _ = internet_close(h_net);
        String::from_utf8(out).ok()
    }
}

pub fn fetch_live_weather() -> Result<WeatherInfo, String> {
    // 1. Resolve approximate city & coordinates by IP
    let mut geo: Option<(f64, f64, String)> = None;
    if let Some(raw) = http_get_string("https://ipwho.is/", true) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let (Some(lat), Some(lon)) = (v["latitude"].as_f64(), v["longitude"].as_f64()) {
                let city = v["city"].as_str().unwrap_or("Local").to_string();
                geo = Some((lat, lon, city));
            }
        }
    }
    if geo.is_none() {
        if let Some(raw) = http_get_string("http://ip-api.com/json/?fields=lat,lon,city", false) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let (Some(lat), Some(lon)) = (v["lat"].as_f64(), v["lon"].as_f64()) {
                    let city = v["city"].as_str().unwrap_or("Local").to_string();
                    geo = Some((lat, lon, city));
                }
            }
        }
    }

    let (lat, lon, city) = geo.ok_or_else(|| "Location lookup failed".to_string())?;

    // 2. Query Open-Meteo current weather
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
        lat, lon
    );
    let raw = http_get_string(&url, true).ok_or_else(|| "Weather fetch failed".to_string())?;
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

    Ok(WeatherInfo {
        city,
        temp_c,
        feels_like_c,
        wind_kmh,
        wmo_code,
        condition: wmo_description(wmo_code).to_string(),
        loading: false,
        error: None,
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
