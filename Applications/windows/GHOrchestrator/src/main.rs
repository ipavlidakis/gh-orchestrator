//! The entry of the app on Windows.

#![forbid(unsafe_code)]
// No console window.
#![windows_subsystem = "windows"]

/// The adapter that shows the dashboard next to the icon.
#[cfg(target_os = "windows")]
struct Dashboard;

#[cfg(target_os = "windows")]
impl gh_desktop_app::TrayWindow for Dashboard {
    fn show(&self, window: &gpui::Window, size: gpui::Size<gpui::Pixels>) {
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        gh_platform_windows::show_dashboard(window, width as u16, height as u16);
    }

    fn hide(&self, window: &gpui::Window) {
        gh_platform_windows::hide_dashboard(window);
    }
}

#[cfg(target_os = "windows")]
fn main() {
    use gh_desktop_app::{Signal, System, TrayEvent, TrayEvents, TrayStart, start};
    use gh_platform_windows::{
        FileStorage, WindowsPlatform, claim_instance, config_home, remove_icon, show_icon,
        show_start_failure,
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
    let background = std::env::args().any(|argument| argument == "--background");
    let events = Arc::<TrayEvents>::default();
    let pushed = events.clone();
    let present = show_icon(move |event| {
        pushed.push(match event {
            gh_platform_windows::TrayEvent::Present(present) => TrayEvent::Present(present),
            gh_platform_windows::TrayEvent::Press => TrayEvent::Press,
            gh_platform_windows::TrayEvent::Click => TrayEvent::Click,
            gh_platform_windows::TrayEvent::Menu(command) => TrayEvent::Menu(command),
        });
    });
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            let platform = WindowsPlatform::new();
            platform.upgrade_login_entry();
            start(
                cx,
                System {
                    platform: Box::new(platform),
                    storage: Arc::new(FileStorage),
                    config_home,
                    launches,
                    // A toast shows its text as it is.
                    reads_markup: || false,
                    notification_obstacle: gh_platform_windows::notification_obstacle,
                    notification_settings: gh_platform_windows::open_notification_settings,
                    tray: Some(TrayStart {
                        events,
                        background,
                        present,
                        window: Some(Box::new(Dashboard)),
                    }),
                },
            );
            STARTING.store(false, Ordering::SeqCst);
        });
    remove_icon();
}

#[cfg(not(target_os = "windows"))]
fn main() {}
