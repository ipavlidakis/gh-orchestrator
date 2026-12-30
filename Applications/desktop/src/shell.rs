//! The shell of Linux and Windows. The dashboard is a normal window. With a tray,
//! closing it puts it away. Without one, closing it ends the app.

use crate::{title_bar, tray::Tray};
use gh_backend::{public_pictures::PictureSource, public_releases::ReleaseSource};
use gh_design_system::{GpuiMenus, IconSource, MenuPort, octicons::Octicons};
use gh_platform::NotificationObstacle;
use gpui::{
    AnyElement, AnyWindowHandle, App, Pixels, SharedString, Size, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, px, size,
};
use platform_composition_ui::{AppWindow, ShellHost, WindowEvent};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Instant};

/// A system where the app hides its dashboard and places it at the tray icon.
/// The composition calls these while it updates the window, so they must not
/// enter the window system before that update is over.
pub trait TrayWindow {
    /// Shows the window with this size, next to the icon, with the keyboard.
    fn show(&self, window: &Window, size: Size<Pixels>);
    fn hide(&self, window: &Window);
}

/// The first height of the dashboard window.
const HEIGHT: f32 = 620.;
const MIN_HEIGHT: f32 = 360.;
/// GPUI adds the Windows frame to a minimum size, but the size that the dashboard
/// is made and shown with includes it. A larger minimum makes Windows widen the
/// window, and the new strip stays black.
const FRAME: f32 = if cfg!(windows) { 16. } else { 0. };
pub const APP_ID: &str = "com.ipavlidakis.GHOrchestrator";

/// The release workflow sets `GHO_VERSION` to the tag that it builds. A build
/// without it says 0.0.0, so that it is easy to see.
const fn version(release: Option<&'static str>) -> &'static str {
    match release {
        Some(tag) => tag,
        None => env!("CARGO_PKG_VERSION"),
    }
}

fn title(kind: &AppWindow) -> SharedString {
    match kind {
        AppWindow::Dashboard => "GHOrchestrator".into(),
        AppWindow::Settings => "GHOrchestrator Settings".into(),
        AppWindow::Viewer(title) => title.clone(),
    }
}

/// Without a tray, closing the dashboard is the way to quit.
fn quits(tray: &Tray, kind: &AppWindow) -> bool {
    *kind == AppWindow::Dashboard && !tray.present()
}

/// Puts the dashboard away when a tray can bring it back. The event enters the
/// app again, so it must wait until the current update is over.
fn dismiss(tray: Rc<Tray>, cx: &mut App) {
    cx.spawn(async move |_| tray.send(WindowEvent::DismissDashboard))
        .detach();
}

/// The drawn close button and Ctrl+W, which read the tray at the time of the click.
fn close(tray: Rc<Tray>, kind: AppWindow) -> impl Fn(AnyWindowHandle, &mut App) + Clone {
    move |window, cx| {
        if quits(&tray, &kind) {
            platform_composition_ui::quit(cx);
        } else if kind == AppWindow::Dashboard {
            dismiss(tray.clone(), cx);
        } else {
            platform_composition_ui::close_window(window, cx);
        }
    }
}

#[derive(Default)]
pub struct DesktopShell {
    pub tray: Rc<Tray>,
    /// The app starts with no window and waits for a tray.
    pub waits_for_tray: bool,
    /// Where the update notice reads the latest release.
    pub releases: Option<Arc<dyn ReleaseSource>>,
    /// Where the viewer reads profile pictures.
    pub pictures: Option<Arc<dyn PictureSource>>,
    /// `--background`: a tray is expected, so no window shows without one.
    pub background: bool,
    pub window: Option<Box<dyn TrayWindow>>,
    /// Asked before each notification.
    pub reads_markup: Option<fn() -> bool>,
    pub notification_obstacle: Option<fn() -> Option<NotificationObstacle>>,
    pub notification_settings: Option<fn()>,
    /// What the close button of the system calls to quit. A test counts it.
    pub quit: Option<fn(&mut App)>,
    /// Show the first dashboard of `window` at once, as after a click.
    pub show_at_start: Cell<bool>,
    dashboard: Cell<Option<AnyWindowHandle>>,
    /// Whether the dashboard of `window` shows. GPUI cannot say.
    shown: Cell<bool>,
    size: Cell<Size<Pixels>>,
}

impl ShellHost for DesktopShell {
    fn markup_probe(&self) -> fn() -> bool {
        self.reads_markup.unwrap_or(|| false)
    }

    fn notification_probe(&self) -> fn() -> Option<NotificationObstacle> {
        self.notification_obstacle.unwrap_or(|| None)
    }

    fn open_notification_settings(&self) {
        if let Some(open) = self.notification_settings {
            open();
        }
    }

    fn icons(&self) -> &'static dyn IconSource {
        &Octicons
    }

    fn path_digest(&self, path: &str) -> Option<String> {
        gh_backend_host::path_digest(path)
    }

    fn menu_port(&self) -> &'static dyn MenuPort {
        &GpuiMenus
    }

    /// There is no menu bar.
    fn install_menus(&self, _: Vec<gpui::Menu>, _: &mut App) {}

    fn install(&self, events: Box<dyn Fn(WindowEvent)>) {
        self.tray.connect(events);
    }

    fn watch(&self, window: &Window, kind: &AppWindow, cx: &mut App) {
        if *kind == AppWindow::Dashboard {
            self.dashboard.set(Some(window.window_handle()));
            // Only for the runner check: a key before the first frame does nothing.
            // The first callback runs before that frame, the second one after it.
            if cfg!(feature = "loopback-fixture") {
                window.on_next_frame(|window, _| {
                    window.on_next_frame(|_, _| eprintln!("the dashboard drew"));
                });
            }
            let tray = self.tray.clone();
            let quit = self.quit.unwrap_or(platform_composition_ui::quit);
            window.on_window_should_close(cx, move |_, cx| {
                if tray.present() {
                    dismiss(tray.clone(), cx);
                    false
                } else {
                    // It quits after this update, or asks first. Either way not now.
                    quit(cx);
                    false
                }
            });
        }
    }

    fn dashboard_lost_focus(&self, cx: &mut App) {
        // A dashboard that the app hid also reports that it lost the focus.
        let hidden = self.window.is_some() && !self.shown.get();
        if self.tray.present() && !hidden {
            eprintln!("the dashboard lost the focus");
            self.tray.hid_for_focus(Instant::now());
            dismiss(self.tray.clone(), cx);
        }
    }

    fn opens_dashboard_at_start(&self) -> bool {
        // A window that can hide opens hidden, and the first click shows it.
        self.window.is_some() || !self.waits_for_tray
    }

    fn dashboard_opened(&self, cx: &mut App) {
        if self.show_at_start.take() {
            // As `dismiss` does: the event enters the app again.
            let tray = self.tray.clone();
            cx.spawn(async move |_| tray.send(WindowEvent::ShowDashboard))
                .detach();
        }
    }

    fn window_options(&self, options: &mut WindowOptions, kind: &AppWindow) {
        let dashboard = *kind == AppWindow::Dashboard;
        options.app_id = Some(APP_ID.into());
        options.show = true;
        options.focus = true;
        // The system draws the title bar and its buttons where it can.
        options.titlebar = Some(TitlebarOptions {
            title: Some(title(kind)),
            ..Default::default()
        });
        options.app_owns_titlebar_drag = false;
        options.window_background = WindowBackgroundAppearance::Opaque;
        if dashboard {
            // Narrower than this, the header and the footer lose their buttons.
            options.window_min_size = options
                .window_bounds
                .map(|bounds| size(bounds.get_bounds().size.width - px(FRAME), px(MIN_HEIGHT)));
            options.kind = WindowKind::Normal;
            options.is_movable = true;
            options.is_minimizable = true;
            if let Some(WindowBounds::Windowed(bounds)) = &mut options.window_bounds {
                // Stay centred with the height of a full list.
                bounds.origin.y -= (px(HEIGHT) - bounds.size.height) / 2.;
                bounds.size.height = px(HEIGHT);
                self.size.set(bounds.size);
            }
        }
        if dashboard && self.window.is_some() {
            // Without an icon and without `--background`, a normal window is the way in.
            let popup = self.tray.present() || self.background;
            if popup {
                options.kind = WindowKind::PopUp;
                options.show = false;
                options.focus = false;
                options.titlebar = Some(TitlebarOptions {
                    title: Some(title(kind)),
                    appears_transparent: true,
                    ..Default::default()
                });
            }
            self.shown.set(!popup);
        }
    }

    fn visible(&self, window: &Window) -> bool {
        let hides = self.window.is_some() && self.dashboard.get() == Some(window.window_handle());
        !hides || self.shown.get()
    }

    fn show_dashboard(&self, window: &Window, show: bool, _: f32, _: bool) -> bool {
        if let Some(native) = &self.window {
            // Before the call, so that the focus loss of a hide counts as ours.
            self.shown.set(show);
            if show {
                native.show(window, self.size.get());
            } else {
                native.hide(window);
            }
            return show;
        }
        if show {
            window.activate_window();
        }
        true
    }

    /// A normal window keeps the size that the person or the system gives it.
    fn resize_dashboard(&self, _: &mut Window, _: f32) {}

    fn fills_window(&self) -> bool {
        true
    }

    fn frame(&self, content: AnyElement, kind: &AppWindow, window: &mut Window) -> AnyElement {
        // The drawn buttons and Ctrl+W close as the system button does in `watch`.
        title_bar::frame(
            content,
            title(kind),
            close(self.tray.clone(), kind.clone()),
            window,
        )
    }

    fn show_settings(&self, window: &Window) {
        window.activate_window();
    }

    fn activate_settings(&self, window: &Window) {
        window.activate_window();
    }

    fn can_dismiss_dashboard(&self) -> bool {
        self.tray.present()
    }

    /// Linux cannot hide a window. A later tray opens a new one.
    fn keeps_hidden_dashboard(&self) -> bool {
        !cfg!(target_os = "linux")
    }

    fn releases(&self) -> Option<Arc<dyn ReleaseSource>> {
        self.releases.clone()
    }

    fn pictures(&self) -> Option<Arc<dyn PictureSource>> {
        self.pictures.clone()
    }

    fn release_files(&self) -> &'static [&'static str] {
        if cfg!(windows) {
            &["-windows-x86_64"]
        } else {
            &["-linux-x86_64", "_amd64.deb"]
        }
    }

    fn version(&self) -> &str {
        version(option_env!("GHO_VERSION"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dashboard_cannot_be_narrower_than_it_is_made() {
        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(gpui::Bounds::new(
                Default::default(),
                size(px(440.), px(200.)),
            ))),
            ..Default::default()
        };
        DesktopShell::default().window_options(&mut options, &AppWindow::Dashboard);
        assert_eq!(
            options.window_min_size,
            Some(size(px(440. - FRAME), px(MIN_HEIGHT)))
        );
    }

    #[test]
    fn a_build_without_a_release_says_so() {
        assert_eq!(version(None), "0.0.0");
        assert_eq!(version(Some("0.9.14")), "0.9.14");
    }
}

// On macOS the composition needs the Swift half of the app, so these do not link.
#[cfg(all(test, not(target_os = "macos")))]
mod composition_tests;
