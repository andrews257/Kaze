use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_FEEDBACK_URL: &str = "https://kaze-feedback.kaze-feedback-app.workers.dev/report";

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path) = env::var("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("x64").join("rc.exe"))
            .filter(|p| p.is_file())
            .collect();
        versions.sort();
        if let Some(latest) = versions.pop() {
            return Some(latest);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=assets/kaze.rc");
    println!("cargo:rerun-if-changed=assets/kaze.ico");
    println!("cargo:rerun-if-env-changed=KAZE_FEEDBACK_URL");
    {
        let url = env::var("KAZE_FEEDBACK_URL").unwrap_or_else(|_| DEFAULT_FEEDBACK_URL.to_owned());
        let host = url
            .trim()
            .strip_prefix("https://")
            .and_then(|url| url.strip_suffix("/report"))
            .filter(|host| {
                host.contains('.')
                    && host.split('.').all(|label| {
                        !label.is_empty()
                            && label
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                    })
            })
            .expect("KAZE_FEEDBACK_URL must be the public HTTPS Worker URL ending in /report");
        println!("cargo:rustc-env=KAZE_FEEDBACK_HOST={host}");
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; exe icon will not be embedded");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("kaze.res");
    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg("assets/kaze.rc")
        .status()
        .expect("failed to invoke rc.exe");
    assert!(status.success(), "rc.exe failed with status {status}");

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
