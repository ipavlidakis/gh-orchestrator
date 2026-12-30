//! Proves how a tray icon opens the dashboard window. All data is synthetic.
//! Each event is one line on stdout, and the runner scripts check those lines.
#![cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]

#[cfg(not(target_os = "windows"))]
mod bus;
#[cfg(not(target_os = "windows"))]
mod dashboard;
#[cfg(target_os = "windows")]
mod win32;
#[cfg(target_os = "windows")]
mod windows;

const TITLE: &str = "GHOrchestrator tray proof";
/// A click on the icon first takes the focus, which closes the window. The click
/// that follows must not open it again.
const REOPEN_GUARD: std::time::Duration = std::time::Duration::from_millis(200);

/// A forgotten run closes itself.
const LIFETIME: std::time::Duration = std::time::Duration::from_secs(180);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(not(target_os = "windows"))]
    match arguments.first().map(String::as_str) {
        Some("watcher") => bus::watcher(!arguments.iter().any(|a| a == "--no-host")),
        Some("other-window") => dashboard::other_window(),
        _ => dashboard::run(),
    }
    #[cfg(target_os = "windows")]
    {
        let _ = arguments;
        windows::run();
    }
}
