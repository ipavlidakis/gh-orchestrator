//! What the composition needs from the window system of one operating system.

use gh_design_system::{IconSource, MenuPort};
use gpui::{
    AnyElement, App, Bounds, NativeView, Pixels, Rgba, SharedString, Window, WindowOptions,
};

#[derive(Clone, Copy)]
pub enum WindowEvent {
    ToggleDashboard,
    OpenSettings,
    DismissDashboard,
    AppearanceChanged,
    VisibilityChanged,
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
    fn watch(&self, window: &Window, dashboard: bool, cx: &mut App);
    /// Changes the options of a window before it opens. A dashboard that opens
    /// with `show` set counts as visible.
    fn window_options(&self, _options: &mut WindowOptions, _dashboard: bool) {}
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
    /// The version of the app. Only a system without the updater reads it.
    fn version(&self) -> &str {
        ""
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
    fn frame(
        &self,
        content: AnyElement,
        _title: SharedString,
        _quits: bool,
        _window: &mut Window,
    ) -> AnyElement {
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

    /// Only a system with a glass material implements these.
    fn has_glass(&self) -> bool {
        false
    }
    fn dashboard_glass(&self, _bounds: Option<Bounds<Pixels>>, _filtered: bool, _warning: bool) {}
    fn dashboard_glass_outline(&self, _index: u8, _color: Rgba) {}
    fn category_glass(&self, _bounds: Option<Bounds<Pixels>>, _selection: &str) {}
    fn category_glass_outline(&self, _color: Rgba) {}
}
