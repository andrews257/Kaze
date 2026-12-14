use windows::Win32::Foundation::{HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SetSuspendState, SYSTEM_POWER_STATUS};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_FORCEIFHUNG, EWX_POWEROFF, EWX_REBOOT, EWX_SHUTDOWN,
    SHTDN_REASON_MAJOR_OTHER, SHTDN_REASON_MINOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerAction {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

impl PowerAction {
    pub const ALL: [PowerAction; 4] = [
        PowerAction::Lock,
        PowerAction::Sleep,
        PowerAction::Restart,
        PowerAction::Shutdown,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Lock => "Lock",
            Self::Sleep => "Sleep",
            Self::Restart => "Restart",
            Self::Shutdown => "Shut down",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Lock => "Lock screen",
            Self::Sleep => "Low-power sleep",
            Self::Restart => "Reboot Windows",
            Self::Shutdown => "Power off PC",
        }
    }

    pub fn confirm_prompt(self) -> &'static str {
        match self {
            Self::Lock => "Lock this session and show the sign-in screen?",
            Self::Sleep => "Put this PC to sleep? Open apps stay in memory.",
            Self::Restart => "Restart this PC? Unsaved work in open apps may be lost.",
            Self::Shutdown => "Shut down this PC? Unsaved work in open apps may be lost.",
        }
    }

    pub fn confirm_button(self) -> &'static str {
        match self {
            Self::Lock => "Lock Now",
            Self::Sleep => "Sleep Now",
            Self::Restart => "Restart Now",
            Self::Shutdown => "Shut Down",
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, Self::Restart | Self::Shutdown)
    }
}

#[derive(Debug, Clone, Default)]
pub struct PowerStatusInfo {
    pub summary: String,
    pub on_battery: bool,
}

pub fn read_power_status() -> PowerStatusInfo {
    unsafe {
        let mut sps = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut sps).is_err() {
            return PowerStatusInfo {
                summary: "Power ready — confirmation required".to_string(),
                on_battery: false,
            };
        }

        let has_battery = (sps.BatteryFlag & 128) == 0 && sps.BatteryLifePercent <= 100;
        let ac_online = sps.ACLineStatus == 1;
        let charging = (sps.BatteryFlag & 8) != 0;

        let summary = if !has_battery {
            "AC Power connected · Desktop".to_string()
        } else if ac_online {
            if charging {
                format!("{}% · Plugged in & charging", sps.BatteryLifePercent)
            } else {
                format!("{}% · Plugged in", sps.BatteryLifePercent)
            }
        } else if sps.BatteryLifeTime != u32::MAX && sps.BatteryLifeTime > 60 {
            let mins = sps.BatteryLifeTime / 60;
            let h = mins / 60;
            let m = mins % 60;
            if h > 0 {
                format!("Battery {}% · {}h {}m remaining", sps.BatteryLifePercent, h, m)
            } else {
                format!("Battery {}% · {}m remaining", sps.BatteryLifePercent, m)
            }
        } else {
            format!("On battery · {}%", sps.BatteryLifePercent)
        };

        PowerStatusInfo {
            summary,
            on_battery: has_battery && !ac_online,
        }
    }
}

unsafe fn enable_shutdown_privilege() -> bool {
    let mut token = HANDLE::default();
    if OpenProcessToken(
        GetCurrentProcess(),
        TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
        &mut token,
    )
    .is_err()
    {
        return false;
    }

    let mut luid = LUID::default();
    let ok_luid = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).is_ok();
    let ok_adj = if ok_luid {
        let mut tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            ..Default::default()
        };
        tp.Privileges[0].Luid = luid;
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None).is_ok()
    } else {
        false
    };

    let _ = windows::Win32::Foundation::CloseHandle(token);
    ok_adj
}

pub fn execute_power_action(action: PowerAction) {
    unsafe {
        match action {
            PowerAction::Lock => {
                let _ = LockWorkStation();
            }
            PowerAction::Sleep => {
                let _ = SetSuspendState(false, false, false);
            }
            PowerAction::Restart => {
                let _ = enable_shutdown_privilege();
                let _ = ExitWindowsEx(
                    EWX_REBOOT | EWX_FORCEIFHUNG,
                    SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER,
                );
            }
            PowerAction::Shutdown => {
                let _ = enable_shutdown_privilege();
                let _ = ExitWindowsEx(
                    EWX_SHUTDOWN | EWX_POWEROFF | EWX_FORCEIFHUNG,
                    SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER,
                );
            }
        }
    }
}
