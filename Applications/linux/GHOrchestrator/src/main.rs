//! The entry of the app on Linux.

#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
fn main() {
    use gh_desktop_app::{Signal, System, TrayEvent, TrayEvents, TrayStart, start};
    use gh_platform_linux::{
        FileStorage, LinuxPlatform, TrayEvent as Item, claim_instance, config_home,
    };
    use gpui::QuitMode;
    use std::sync::Arc;

    let launches = Arc::<Signal>::default();
    let raised = launches.clone();
    let Some(instance) = claim_instance(move || raised.raise()) else {
        return;
    };

    // The autostart entry passes this: wait for a panel and open no window.
    let background = std::env::args_os().any(|argument| argument == "--background");
    let events = Arc::<TrayEvents>::default();
    let reported = events.clone();
    instance.show_tray(move |event| {
        reported.push(match event {
            Item::Present(present) => TrayEvent::Present(present),
            Item::Click => TrayEvent::Click,
            Item::Menu(command) => TrayEvent::Menu(command),
        });
    });

    let config_home = config_home().expect("a directory for settings");
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            start(
                cx,
                System {
                    platform: Box::new(LinuxPlatform::new()),
                    storage: Arc::new(FileStorage),
                    config_home,
                    launches,
                    reads_markup: gh_platform_linux::notifications_read_markup,
                    notification_obstacle: gh_platform_linux::notification_obstacle,
                    // A service of the session has no settings of one app to open.
                    notification_settings: || {},
                    tray: Some(TrayStart {
                        events,
                        background,
                        present: false,
                        window: None,
                    }),
                },
            );
        });
}

#[cfg(not(target_os = "linux"))]
fn main() {}
