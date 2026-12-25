use gh_design_system::{IconSource, Palette};
use gh_platform::Platform;
use gh_platform_macos::WindowEvent;
use gpui::{App, AsyncApp};
use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;

pub use gh_platform_macos::{
    activate_settings, dashboard, resize_dashboard, show_settings, visible, watch,
};

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static SERVICES: OnceCell<Box<dyn Platform>> = const { OnceCell::new() };
}

pub fn install_services(services: Box<dyn Platform>) {
    SERVICES.with(|slot| assert!(slot.set(services).is_ok(), "platform already installed"));
}

pub fn install(composition: &crate::Composition, cx: &App) {
    APP.set(Some(cx.to_async()));
    let composition = std::rc::Rc::downgrade(composition);
    gh_platform_macos::install(move |event| {
        let Some(composition) = composition.upgrade() else {
            return;
        };
        let composition = &composition;
        update(|cx| match event {
            WindowEvent::ToggleDashboard => crate::toggle_dashboard(composition, cx),
            WindowEvent::OpenSettings => crate::dispatch(
                composition,
                platform_composition_core::frontend::Event::OpenSettings,
                cx,
            ),
            WindowEvent::DismissDashboard => crate::dismiss_dashboard(composition, true, cx),
            WindowEvent::AppearanceChanged => cx.refresh_windows(),
            WindowEvent::VisibilityChanged => crate::sync_settings_visibility(composition, cx),
        });
    });
}

pub fn update(callback: impl FnOnce(&mut App)) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.update(callback);
    }
}

fn with_services<T>(operation: impl FnOnce(&dyn Platform) -> T) -> T {
    SERVICES.with(|slot| operation(slot.get().expect("platform installed").as_ref()))
}

pub fn symbol(name: &str, color: u32) -> Option<gpui::RenderImage> {
    let icon = with_services(|platform| platform.icon(name, color))?;
    let buffer = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba)?;
    Some(gpui::RenderImage::new([image::Frame::new(buffer)]))
}

pub fn compare_names(left: &str, right: &str) -> Ordering {
    with_services(|platform| platform.compare_names(left, right))
}

pub fn set_dock(visible: bool) {
    with_services(|platform| platform.set_dock_visible(visible));
}

pub fn appearance() -> (bool, bool) {
    let appearance = with_services(|platform| platform.appearance());
    (appearance.dark, appearance.solid)
}

pub fn open_url(url: &str) {
    with_services(|platform| platform.open_url(url));
}

pub fn copy(text: &str) {
    with_services(|platform| platform.copy(text));
}

pub fn set_login(enabled: bool) {
    with_services(|platform| platform.set_login_enabled(enabled));
}

pub fn observe_appearance(window: &gpui::Window) {
    window.observe_window_appearance(|window, _| window.refresh()).detach();
}

pub fn palette(window: &gpui::Window) -> Palette {
    Palette::for_window(window.appearance(), appearance().1)
}

pub struct Symbols;

impl IconSource for Symbols {
    fn symbol(&self, name: &str, color: u32) -> Option<gpui::RenderImage> {
        symbol(name, color)
    }
}
