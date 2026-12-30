use crate::shell::{ShellHost, WindowEvent};
use gh_design_system::Palette;
use gh_platform::{Platform, WebUrl};
use gpui::{AnyElement, App, AsyncApp, SharedString, Window};
use std::cell::{OnceCell, RefCell};
use std::cmp::Ordering;

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static SERVICES: OnceCell<Box<dyn Platform>> = const { OnceCell::new() };
    static SHELL: OnceCell<&'static dyn ShellHost> = const { OnceCell::new() };
}

pub fn install_shell(host: &'static dyn ShellHost) {
    SHELL.with(|slot| assert!(slot.set(host).is_ok(), "shell already installed"));
}

pub fn shell() -> &'static dyn ShellHost {
    SHELL.with(|slot| *slot.get().expect("shell installed"))
}

pub fn watch(window: &Window, dashboard: bool, cx: &mut App) {
    shell().watch(window, dashboard, cx);
}

pub fn visible(window: &Window) -> bool {
    shell().visible(window)
}

pub fn dashboard(window: &Window, show: bool, height: f32, restore_focus: bool) -> bool {
    shell().show_dashboard(window, show, height, restore_focus)
}

pub fn resize_dashboard(window: &mut Window, height: f32) {
    shell().resize_dashboard(window, height);
}

pub fn show_settings(window: &Window) {
    shell().show_settings(window);
}

pub fn activate_settings(window: &Window) {
    shell().activate_settings(window);
}

pub fn install_services(services: Box<dyn Platform>) {
    SERVICES.with(|slot| assert!(slot.set(services).is_ok(), "platform already installed"));
}

pub fn install(composition: &crate::Composition, cx: &App) {
    APP.set(Some(cx.to_async()));
    let composition = std::rc::Rc::downgrade(composition);
    shell().install(Box::new(move |event| {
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
            WindowEvent::AppearanceChanged => {
                crate::viewer::refresh_appearance(cx);
                cx.refresh_windows();
            }
            WindowEvent::VisibilityChanged => crate::sync_settings_visibility(composition, cx),
        });
    }));
}

pub fn update(callback: impl FnOnce(&mut App)) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.update(callback);
    }
}

fn with_services<T>(operation: impl FnOnce(&dyn Platform) -> T) -> T {
    SERVICES.with(|slot| operation(slot.get().expect("platform installed").as_ref()))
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

/// The root of every window. It adds a title bar where the system draws none.
/// `quits` says that closing this window ends the app.
pub fn frame(
    content: AnyElement,
    title: impl Into<SharedString>,
    quits: bool,
    window: &mut Window,
) -> AnyElement {
    shell().frame(content, title.into(), quits, window)
}

pub fn open_url(url: &str) {
    if let Some(url) = WebUrl::parse(url) {
        with_services(|platform| platform.open_url(&url));
    }
}

pub fn set_login(enabled: bool) {
    with_services(|platform| platform.set_login_enabled(enabled));
}

pub fn login_state() -> Option<std::io::Result<bool>> {
    with_services(|platform| platform.login_state())
}

pub fn observe_appearance(window: &gpui::Window) {
    window
        .observe_window_appearance(|window, _| window.refresh())
        .detach();
}

pub fn palette(window: &gpui::Window) -> Palette {
    Palette::for_window(window.appearance(), appearance().1)
}
