//! The entry of the app on Windows.

#![forbid(unsafe_code)]
// No console window.
#![windows_subsystem = "windows"]
#[cfg(target_os = "windows")]
fn main() {
    use gh_desktop_app::{System, start};
    use gh_platform_windows::{FileStorage, WindowsPlatform, config_home};
    use gpui::QuitMode;
    use std::sync::Arc;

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
                },
            );
        });
}

#[cfg(not(target_os = "windows"))]
fn main() {}
