//! What the Linux and Windows apps share. Each binary supplies its platform.

#![forbid(unsafe_code)]

mod backend;
mod config;
#[cfg(feature = "loopback-fixture")]
mod editor_page;
#[cfg(all(feature = "loopback-fixture", windows))]
mod opener;
mod shell;
mod signal;
mod title_bar;
mod tray;

pub use shell::TrayWindow;
pub use signal::Signal;
pub use tray::{TrayEvent, TrayEvents};

use gh_backend_host::{PublicPictures, PublicReleases};
use gh_platform::{NotificationObstacle, Platform, Storage};
use gpui::{App, KeyBinding};
use platform_composition_ui::{Adapters, WindowEvent, end_on_panic, start_with};
use std::{path::PathBuf, sync::Arc, time::Instant};

/// What differs between the systems.
pub struct System {
    pub platform: Box<dyn Platform>,
    pub storage: Arc<dyn Storage>,
    /// The directory that holds the settings of all apps.
    pub config_home: PathBuf,
    /// The binary raises this when a second launch asks for the dashboard.
    pub launches: Arc<Signal>,
    /// `None` on a system without a tray adapter yet.
    pub tray: Option<TrayStart>,
    /// Whether the system reads the body of a notification as markup.
    pub reads_markup: fn() -> bool,
    /// What stops the notices of the system.
    pub notification_obstacle: fn() -> Option<NotificationObstacle>,
    /// Opens the notification settings, where the system can turn an app off.
    pub notification_settings: fn(),
}

pub struct TrayStart {
    /// The adapter pushes here.
    pub events: Arc<TrayEvents>,
    /// The app opens no window at start, also not without a tray.
    pub background: bool,
    /// Whether the icon is there before the app starts.
    pub present: bool,
    /// Set where the app can hide its dashboard and place it at the icon.
    pub window: Option<Box<dyn TrayWindow>>,
}

/// Starts the app. With a tray adapter run GPUI with `QuitMode::Explicit`, else with
/// `QuitMode::LastWindowClosed`.
pub fn start(cx: &mut App, system: System) {
    end_on_panic();
    // Notifications name the app by this.
    cx.set_app_identity(shell::APP_ID, "GHOrchestrator");
    #[cfg(feature = "loopback-fixture")]
    if let Some(page) = std::env::var_os("GHO_EDITOR_PAGE") {
        editor_page::open(cx, page == "measure");
        cx.activate(true);
        return;
    }
    let config = config::load();
    // The release request shares nothing with the authenticated client.
    let releases = PublicReleases::new(config::releases());
    let backend = backend::HostPump::start(config, cx);
    let path = system.config_home.join("GHOrchestrator/settings.json");
    #[cfg(all(feature = "loopback-fixture", windows))]
    let system = opener::record(system);
    let mut shell = shell::DesktopShell::default();
    // The first report of the adapter decides.
    shell.waits_for_tray = system.tray.is_some();
    shell.reads_markup = Some(system.reads_markup);
    shell.notification_obstacle = Some(system.notification_obstacle);
    shell.notification_settings = Some(system.notification_settings);
    shell.releases = Some(Arc::new(releases));
    shell.pictures = Some(Arc::new(PublicPictures::new(config::releases())));
    let start = system.tray.map(|mut start| {
        shell.tray.set_present(start.present);
        shell.background = start.background;
        shell.window = start.window.take();
        // A person who starts the app sees it: Windows hides a new icon at first.
        shell
            .show_at_start
            .set(shell.window.is_some() && start.present && !start.background);
        start
    });
    let shell = Box::leak(Box::new(shell));
    let tray = shell.tray.clone();
    if let Some(start) = start {
        let tray = tray.clone();
        cx.spawn(async move |_| {
            loop {
                for event in start.events.take().await {
                    tray.take(event, start.background, Instant::now());
                }
            }
        })
        .detach();
    }
    let launches = system.launches;
    start_with(
        cx,
        Adapters {
            backend: Box::new(backend),
            platform: system.platform,
            storage: system.storage,
        },
        shell,
        path,
        false,
    );
    bind_window_keys(platform_composition_ui::quit, cx);
    cx.spawn(async move |_| {
        loop {
            launches.raised().await;
            eprintln!("a second launch asked for the dashboard");
            tray.send(WindowEvent::ShowDashboard);
        }
    })
    .detach();
    cx.activate(true);
}

gpui::actions!(gh_desktop, [Quit]);

/// Ctrl+W closes a window and Ctrl+Q quits, from each window. `quit` asks first
/// if a window holds a draft.
fn bind_window_keys(quit: impl Fn(&mut App) -> bool + 'static, cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-w", title_bar::CloseWindow, None),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
    cx.on_action(move |_: &Quit, cx| {
        quit(cx);
    });
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    #[gpui::test]
    fn control_q_quits_from_a_window(cx: &mut gpui::TestAppContext) {
        let quits = Rc::new(Cell::new(0));
        let seen = quits.clone();
        cx.update(|cx| {
            let quit = move |_: &mut App| {
                seen.set(seen.get() + 1);
                true
            };
            bind_window_keys(quit, cx);
        });
        cx.add_empty_window().simulate_keystrokes("ctrl-q");
        assert_eq!(quits.get(), 1);
    }
}
