use crate::state::FeedbackKind;
use serde_json::json;
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_FEEDBACK_RESULT: u32 = WM_APP + 13;

const HOST: Option<&str> = option_env!("KAZE_FEEDBACK_HOST");

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum FeedbackStatus {
    #[default]
    Idle,
    Sending,
    Sent,
    RateLimited,
    Failed,
}

pub fn configured() -> bool {
    HOST.is_some()
}

pub fn submit(hwnd: HWND, kind: FeedbackKind, message: String) -> std::io::Result<()> {
    let hwnd = hwnd.0 as usize;
    std::thread::Builder::new()
        .name("kaze-feedback".into())
        .spawn(move || {
            let kind = match kind {
                FeedbackKind::Bug => "bug",
                FeedbackKind::Feedback => "feedback",
                FeedbackKind::Feature => "feature",
            };
            let payload = json!({
                "type": kind,
                "message": message,
                "app_version": env!("CARGO_PKG_VERSION"),
            });
            let status = HOST
                .and_then(|host| post(host, payload.to_string().as_bytes()))
                .unwrap_or(0);
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd as *mut c_void),
                    WM_FEEDBACK_RESULT,
                    WPARAM(status as usize),
                    LPARAM(0),
                );
            }
        })?;
    Ok(())
}

struct InternetHandle(NonNull<c_void>);

impl Drop for InternetHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0.as_ptr());
        }
    }
}

fn post(host: &str, payload: &[u8]) -> Option<u32> {
    let headers: Vec<u16> = "Content-Type: application/json\r\n"
        .encode_utf16()
        .collect();
    let size = u32::try_from(payload.len()).ok()?;
    unsafe {
        let session = InternetHandle(NonNull::new(WinHttpOpen(
            w!("Kaze Feedback"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?);
        WinHttpSetTimeouts(session.0.as_ptr(), 5000, 5000, 5000, 15000).ok()?;
        let connection = InternetHandle(NonNull::new(WinHttpConnect(
            session.0.as_ptr(),
            &HSTRING::from(host),
            443,
            0,
        ))?);
        let request = InternetHandle(NonNull::new(WinHttpOpenRequest(
            connection.0.as_ptr(),
            w!("POST"),
            w!("/report"),
            PCWSTR::null(),
            PCWSTR::null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?);
        let request = request.0.as_ptr();
        WinHttpSetOption(
            Some(request),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(
            request,
            Some(&headers),
            Some(payload.as_ptr().cast()),
            size,
            size,
            0,
        )
        .ok()?;
        WinHttpReceiveResponse(request, null_mut()).ok()?;

        let mut status = 0u32;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut status_len,
            null_mut(),
        )
        .ok()?;
        Some(status)
    }
}
