//! The entry of the app on Linux.

#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
fn main() {
    use gh_desktop_app::{Signal, System, start};
    use gh_platform_linux::{FileStorage, LinuxPlatform, claim_instance, config_home};
    use gpui::QuitMode;
    use std::sync::Arc;

    let launches = Arc::<Signal>::default();
    let raised = launches.clone();
    let Some(_instance) = claim_instance(move || raised.raise()) else {
        return;
    };

    let config_home = config_home().expect("a directory for settings");
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            start(
                cx,
                System {
                    platform: Box::new(LinuxPlatform::new()),
                    storage: Arc::new(FileStorage),
                    config_home,
                    launches,
                },
            );
        });
}

#[cfg(not(target_os = "linux"))]
fn main() {}
