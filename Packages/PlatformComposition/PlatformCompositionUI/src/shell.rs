//! What the composition needs from the window system of one operating system.

use gh_backend::{public_pictures::PictureSource, public_releases::ReleaseSource};
use gh_design_system::{IconSource, MenuPort};
use gh_platform::NotificationObstacle;
use gpui::{
    AnyElement, App, Bounds, NativeView, Pixels, Rgba, SharedString, Window, WindowOptions,
};

#[derive(Clone, Copy)]
pub enum WindowEvent {
    ToggleDashboard,
    /// Shows the dashboard and brings it to the front. Never hides it.
    ShowDashboard,
    OpenSettings,
    DismissDashboard,
    AppearanceChanged,
    VisibilityChanged,
    /// As the Quit entry of the dashboard.
    Quit,
}

/// Which window of the app a call is about. Closing the dashboard ends an app
/// without a tray. Each other window closes by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppWindow {
    Dashboard,
    Settings,
    /// A pull request viewer, with its title.
    Viewer(SharedString),
}

/// A sidebar that the system draws for the Settings window.
pub trait SettingsSidebar {
    fn view(&self) -> NativeView;
    fn update(&self, pane: isize, version: &str);
}

/// The host places the dashboard window. A Wayland client cannot place its own
/// window, so nothing here names a position.
pub trait ShellHost {
    fn icons(&self) -> &'static dyn IconSource;
    fn menu_port(&self) -> &'static dyn MenuPort;
    /// Adds the standard edit menu and its keys before the menus of the app.
    fn install_menus(&self, menus: Vec<gpui::Menu>, cx: &mut App);
    fn install(&self, events: Box<dyn Fn(WindowEvent)>);
    fn watch(&self, window: &Window, kind: &AppWindow, cx: &mut App);
    /// Changes the options of a window before it opens. A dashboard that opens
    /// with `show` set counts as visible.
    fn window_options(&self, _options: &mut WindowOptions, _kind: &AppWindow) {}
    /// Whether Escape and the app can put the dashboard away. A system where
    /// nothing brings it back says no.
    fn can_dismiss_dashboard(&self) -> bool {
        true
    }
    /// When false, the composition removes the window of a dashboard that goes
    /// away and opens a new one to show it.
    fn keeps_hidden_dashboard(&self) -> bool {
        true
    }
    /// The dashboard window had the focus and lost it.
    fn dashboard_lost_focus(&self, _: &mut App) {}
    /// A new dashboard window exists and the composition knows it.
    fn dashboard_opened(&self, _: &mut App) {}
    /// When false, the app starts without a dashboard. The first toggle opens it.
    fn opens_dashboard_at_start(&self) -> bool {
        true
    }
    /// The version of the app. Only a system without the updater reads it.
    fn version(&self) -> &str {
        ""
    }
    /// Where a system without the updater reads the latest release. Without
    /// one there is no update notice.
    fn releases(&self) -> Option<std::sync::Arc<dyn ReleaseSource>> {
        None
    }
    /// Where a system without the macOS services reads profile pictures. Without
    /// one the viewer shows initials.
    fn pictures(&self) -> Option<std::sync::Arc<dyn PictureSource>> {
        None
    }
    /// The hex SHA-256 of a path, by which a link names a file of a diff. A
    /// system without the macOS services needs it.
    fn path_digest(&self, _path: &str) -> Option<String> {
        None
    }
    /// The name parts of the release files for this system.
    fn release_files(&self) -> &'static [&'static str] {
        &[]
    }
    /// Whether the dashboard takes the size of its window.
    fn fills_window(&self) -> bool {
        false
    }
    fn visible(&self, window: &Window) -> bool;
    /// Shows or hides the dashboard and returns whether it is visible.
    fn show_dashboard(&self, window: &Window, show: bool, height: f32, restore_focus: bool)
    -> bool;
    fn resize_dashboard(&self, window: &mut Window, height: f32);
    /// Puts what the system does not draw around the content of a window.
    /// Views call `platform::frame`.
    fn frame(&self, content: AnyElement, _kind: &AppWindow, _window: &mut Window) -> AnyElement {
        content
    }
    fn show_settings(&self, window: &Window);
    fn activate_settings(&self, window: &Window);
    fn settings_sidebar(
        &self,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<Box<dyn SettingsSidebar>> {
        None
    }

    /// The system delivers notifications, has a Dock and an in-app pull request
    /// window, and draws the sidebar and the search field of Settings itself.
    fn native_features(&self) -> bool {
        false
    }

    /// Whether the system reads the body of a notification as markup. It can block, so the
    /// answer is asked off the UI thread.
    fn markup_probe(&self) -> fn() -> bool {
        || false
    }

    /// What stops the notices of this system. It can block, so it is asked off the UI
    /// thread.
    fn notification_probe(&self) -> fn() -> Option<NotificationObstacle> {
        || None
    }

    /// Opens the notification settings of a system that has them.
    fn open_notification_settings(&self) {}

    /// Only a system with a glass material implements these.
    fn has_glass(&self) -> bool {
        false
    }
    fn dashboard_glass(&self, _bounds: Option<Bounds<Pixels>>, _filtered: bool, _warning: bool) {}
    fn dashboard_glass_outline(&self, _index: u8, _color: Rgba) {}
    fn category_glass(&self, _bounds: Option<Bounds<Pixels>>, _selection: &str) {}
    fn category_glass_outline(&self, _color: Rgba) {}
}
