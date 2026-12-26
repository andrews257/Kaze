#[cfg(not(feature = "store"))]
use std::path::Path;
#[cfg(not(feature = "store"))]
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
#[cfg(not(feature = "store"))]
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};
#[cfg(not(feature = "store"))]
use windows::core::{w, PCWSTR};

#[cfg(not(feature = "store"))]
const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
#[cfg(not(feature = "store"))]
const VALUE_NAME: PCWSTR = w!("Kaze");
#[cfg(not(feature = "store"))]
const LEGACY_VALUE_NAME: PCWSTR = w!("Athena");

#[cfg(not(feature = "store"))]
pub fn format_startup_command(exe_path: &Path) -> String {
    format!("\"{}\"", exe_path.display())
}

#[cfg(not(feature = "store"))]
fn encode_utf16_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Registers or removes Kaze at Windows sign-in.
/// - Standard build: uses `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
/// - Microsoft Store (MSIX) build: uses WinRT `StartupTask` declared in `AppxManifest.xml`.
#[cfg(feature = "store")]
pub fn sync_startup_registration(enabled: bool) -> bool {
    use windows::core::HSTRING;
    use windows::ApplicationModel::{StartupTask, StartupTaskState};

    let task_id = HSTRING::from("KazeStartupTask");
    let Ok(op) = StartupTask::GetAsync(&task_id) else {
        return false;
    };
    let Ok(task) = op.get() else {
        return false;
    };

    if enabled {
        let Ok(state) = task.State() else {
            return false;
        };
        match state {
            StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy => true,
            StartupTaskState::Disabled => task
                .RequestEnableAsync()
                .ok()
                .and_then(|req| req.get().ok())
                .is_some_and(|next| {
                    matches!(
                        next,
                        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
                    )
                }),
            _ => false,
        }
    } else {
        task.Disable().is_ok()
    }
}

/// Registers or removes Kaze in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`
/// so Windows launches the current executable automatically on sign-in.
#[cfg(not(feature = "store"))]
pub fn sync_startup_registration(enabled: bool) -> bool {
    if enabled {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let cmd = format_startup_command(&exe);
        let wide = encode_utf16_nul(&cmd);
        unsafe {
            let mut hkey = HKEY::default();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_READ | KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
            .is_err()
            {
                return false;
            }

            let already_set = read_reg_sz_utf16(hkey, VALUE_NAME).as_deref() == Some(wide.as_slice());
            let ok = if already_set {
                true
            } else {
                let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
                RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(bytes)).is_ok()
            };
            let _ = RegDeleteValueW(hkey, LEGACY_VALUE_NAME);
            let _ = RegCloseKey(hkey);
            ok
        }
    } else {
        unsafe {
            let mut hkey = HKEY::default();
            let open_res = RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_WRITE, &mut hkey);
            if open_res != ERROR_SUCCESS {
                return open_res == ERROR_FILE_NOT_FOUND;
            }
            let del_res = RegDeleteValueW(hkey, VALUE_NAME);
            let _ = RegDeleteValueW(hkey, LEGACY_VALUE_NAME);
            let _ = RegCloseKey(hkey);
            del_res == ERROR_SUCCESS || del_res == ERROR_FILE_NOT_FOUND
        }
    }
}

#[cfg(not(feature = "store"))]
unsafe fn read_reg_sz_utf16(hkey: HKEY, name: PCWSTR) -> Option<Vec<u16>> {
    let mut byte_len: u32 = 0;
    let mut reg_type = REG_VALUE_TYPE::default();
    if RegQueryValueExW(hkey, name, None, Some(&mut reg_type), None, Some(&mut byte_len)).is_err()
    {
        return None;
    }
    if reg_type != REG_SZ || byte_len < 2 || byte_len > 4096 {
        return None;
    }
    let u16_len = (byte_len as usize).div_ceil(2);
    let mut buf = vec![0u16; u16_len];
    if RegQueryValueExW(
        hkey,
        name,
        None,
        None,
        Some(buf.as_mut_ptr().cast()),
        Some(&mut byte_len),
    )
    .is_err()
    {
        return None;
    }
    let actual_u16 = (byte_len as usize / 2).min(buf.len());
    buf.truncate(actual_u16);
    if !buf.ends_with(&[0]) {
        buf.push(0);
    }
    Some(buf)
}

#[cfg(all(test, not(feature = "store")))]
mod tests {
    use super::{encode_utf16_nul, format_startup_command};
    use std::path::Path;

    #[test]
    fn quotes_executable_path_and_nul_terminates() {
        let cmd = format_startup_command(Path::new(r"D:\My creations\Kaze\kaze.exe"));
        assert_eq!(cmd, r#""D:\My creations\Kaze\kaze.exe""#);
        let wide = encode_utf16_nul(&cmd);
        assert_eq!(wide.last(), Some(&0));
    }
}
