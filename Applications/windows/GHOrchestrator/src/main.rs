//! The entry of the app on Windows.

#![forbid(unsafe_code)]
// No console window.
#![windows_subsystem = "windows"]
#[cfg(target_os = "windows")]
fn main() {
    use gh_desktop_app::{Signal, System, start};
    use gh_platform_windows::{
        FileStorage, WindowsPlatform, claim_instance, config_home, show_start_failure,
    };
    use gpui::QuitMode;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let launches = Arc::<Signal>::default();
    let raised = launches.clone();
    if !claim_instance(move || raised.raise()) {
        return;
    }

    // One message for a panic during the start. The text names no path or value.
    static STARTING: AtomicBool = AtomicBool::new(true);
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        if STARTING.swap(false, Ordering::SeqCst) {
            show_start_failure();
        }
    }));

    let config_home = config_home().expect("a directory for settings");
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            start(
                cx,
                System {
                    platform: Box::new(WindowsPlatform::new()),
                    storage: Arc::new(FileStorage),
                    config_home,
                    launches,
                    tray: None,
                },
            );
            STARTING.store(false, Ordering::SeqCst);
        });
}

#[cfg(not(target_os = "windows"))]
fn main() {}
