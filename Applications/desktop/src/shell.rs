//! The shell of a system without a tray so far: the dashboard is a normal
//! window, and closing it ends the app.

use crate::title_bar;
use gh_design_system::{GpuiMenus, IconSource, MenuPort, octicons::Octicons};
use gpui::{
    AnyElement, App, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, px,
};
use platform_composition_ui::{AppWindow, ShellHost, WindowEvent};

/// The first height of the dashboard window.
const HEIGHT: f32 = 620.;
const APP_ID: &str = "com.ipavlidakis.GHOrchestrator";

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

/// There is no tray, so closing the dashboard is the way to quit.
fn quits(kind: &AppWindow) -> bool {
    *kind == AppWindow::Dashboard
}

pub struct NormalWindowShell;

impl ShellHost for NormalWindowShell {
    fn icons(&self) -> &'static dyn IconSource {
        &Octicons
    }

    fn menu_port(&self) -> &'static dyn MenuPort {
        &GpuiMenus
    }

    /// There is no menu bar.
    fn install_menus(&self, _: Vec<gpui::Menu>, _: &mut App) {}

    /// There is no tray, so no event comes.
    fn install(&self, _: Box<dyn Fn(WindowEvent)>) {}

    fn watch(&self, window: &Window, kind: &AppWindow, cx: &mut App) {
        if quits(kind) {
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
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
            options.kind = WindowKind::Normal;
            options.is_movable = true;
            options.is_minimizable = true;
            if let Some(WindowBounds::Windowed(bounds)) = &mut options.window_bounds {
                // Stay centred with the height of a full list.
                bounds.origin.y -= (px(HEIGHT) - bounds.size.height) / 2.;
                bounds.size.height = px(HEIGHT);
            }
        }
    }

    fn visible(&self, _: &Window) -> bool {
        true
    }

    fn show_dashboard(&self, window: &Window, show: bool, _: f32, _: bool) -> bool {
        if show {
            window.activate_window();
        }
        true
    }

    /// A normal window keeps the size that the person or the system gives it.
    fn resize_dashboard(&self, _: &mut Window, _: f32) {}

    // ponytail: the viewer lacks the timeline, status card and inline threads, so
    // only the fixture build opens it. Remove this when they are there.
    fn in_app_viewer(&self) -> bool {
        cfg!(feature = "loopback-fixture")
    }

    fn fills_window(&self) -> bool {
        true
    }

    fn frame(&self, content: AnyElement, kind: &AppWindow, window: &mut Window) -> AnyElement {
        // The drawn buttons and Ctrl+W close as the system button does in `watch`.
        title_bar::frame(content, title(kind), quits(kind), window)
    }

    fn show_settings(&self, window: &Window) {
        window.activate_window();
    }

    fn activate_settings(&self, window: &Window) {
        window.activate_window();
    }

    fn can_dismiss_dashboard(&self) -> bool {
        false
    }

    /// Linux cannot hide a window. A later tray opens a new one.
    fn keeps_hidden_dashboard(&self) -> bool {
        !cfg!(target_os = "linux")
    }

    fn version(&self) -> &str {
        version(option_env!("GHO_VERSION"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_without_a_release_says_so() {
        assert_eq!(version(None), "0.0.0");
        assert_eq!(version(Some("0.9.14")), "0.9.14");
    }
}
