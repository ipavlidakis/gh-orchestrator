//! The macOS shell: AppKit windows, menus, symbols and glass.

use crate::shell::{AppWindow, SettingsSidebar, ShellHost, WindowEvent};
use gh_backend::public_pictures::{NoPicture, Picture, PictureSource};
use gh_design_system::{IconSource, MenuPort};
use gh_design_system_macos::{MountedSettingsSidebar, NativeControls, Symbols};
use gh_platform_macos as native;
use gpui::{App, Bounds, NativeView, Pixels, Rgba, Window};
use std::sync::Arc;

pub struct MacShell;

impl ShellHost for MacShell {
    fn icons(&self) -> &'static dyn IconSource {
        &Symbols
    }

    fn pictures(&self) -> Option<Arc<dyn PictureSource>> {
        Some(Arc::new(Pictures))
    }

    fn menu_port(&self) -> &'static dyn MenuPort {
        &NativeControls
    }

    fn install_menus(&self, menus: Vec<gpui::Menu>, cx: &mut App) {
        gh_design_system_macos::install_menus(menus, cx);
    }

    fn install(&self, events: Box<dyn Fn(WindowEvent)>) {
        use native::WindowEvent as Native;
        native::install(move |event| {
            events(match event {
                Native::ToggleDashboard => WindowEvent::ToggleDashboard,
                Native::OpenSettings => WindowEvent::OpenSettings,
                Native::DismissDashboard => WindowEvent::DismissDashboard,
                Native::AppearanceChanged => WindowEvent::AppearanceChanged,
                Native::VisibilityChanged => WindowEvent::VisibilityChanged,
            })
        });
    }

    fn watch(&self, window: &Window, kind: &AppWindow, _cx: &mut App) {
        native::watch(window, *kind == AppWindow::Dashboard);
        if matches!(kind, AppWindow::Viewer(_)) {
            native::tab_viewer(window);
        }
    }

    fn visible(&self, window: &Window) -> bool {
        native::visible(window)
    }

    fn show_dashboard(
        &self,
        window: &Window,
        show: bool,
        height: f32,
        restore_focus: bool,
    ) -> bool {
        native::dashboard(window, show, height, restore_focus)
    }

    fn resize_dashboard(&self, window: &mut Window, height: f32) {
        native::resize_dashboard(window, height);
    }

    fn show_settings(&self, window: &Window) {
        native::show_settings(window);
    }

    fn activate_settings(&self, window: &Window) {
        native::activate_settings(window);
    }

    fn settings_sidebar(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Box<dyn SettingsSidebar>> {
        let sidebar = MountedSettingsSidebar::new(window, cx)?;
        Some(Box::new(Sidebar(sidebar)))
    }

    fn native_features(&self) -> bool {
        true
    }

    fn has_glass(&self) -> bool {
        native::dashboard_has_glass()
    }

    fn dashboard_glass(&self, bounds: Option<Bounds<Pixels>>, filtered: bool, warning: bool) {
        native::dashboard_glass(bounds.map(frame), filtered, warning);
    }

    fn dashboard_glass_outline(&self, index: u8, color: Rgba) {
        native::dashboard_glass_outline(index, color.into());
    }

    fn category_glass(&self, bounds: Option<Bounds<Pixels>>, selection: &str) {
        native::dashboard_category_glass(bounds.map(frame), selection);
    }

    fn category_glass_outline(&self, color: Rgba) {
        native::dashboard_category_glass_outline(color.into());
    }
}

/// The pictures of bodies. The system reads them, so its proxy and certificates
/// apply. The Swift viewer loads the profile pictures.
struct Pictures;

impl PictureSource for Pictures {
    fn avatar(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn image(&self, address: &str) -> Result<Picture, NoPicture> {
        gh_pictures::read(address, |address| {
            native::viewer::fetch_picture(address, gh_pictures::IMAGE_BYTE_LIMIT as usize)
                .ok_or(NoPicture::Failed)
        })
    }
}

struct Sidebar(MountedSettingsSidebar);

impl SettingsSidebar for Sidebar {
    fn view(&self) -> NativeView {
        self.0.view()
    }

    fn update(&self, pane: isize, version: &str) {
        self.0.update(pane, version);
    }
}

fn frame(bounds: Bounds<Pixels>) -> [f64; 4] {
    [
        f64::from(f32::from(bounds.origin.x)),
        f64::from(f32::from(bounds.origin.y)),
        f64::from(f32::from(bounds.size.width)),
        f64::from(f32::from(bounds.size.height)),
    ]
}
