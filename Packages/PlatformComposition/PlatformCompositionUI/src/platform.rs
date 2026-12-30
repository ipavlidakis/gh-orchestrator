use crate::shell::{AppWindow, ShellHost, WindowEvent};
use gh_design_system::Palette;
use gh_platform::{Platform, WebUrl};
use gpui::{AnyElement, App, AsyncApp, Window};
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

pub fn watch(window: &Window, kind: &AppWindow, cx: &mut App) {
    shell().watch(window, kind, cx);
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

/// Keeps the app for calls that come from outside of GPUI.
pub fn keep(cx: &App) {
    APP.set(Some(cx.to_async()));
}

pub fn install(composition: &crate::Composition, cx: &App) {
    keep(cx);
    let composition = std::rc::Rc::downgrade(composition);
    shell().install(Box::new(move |event| {
        let Some(composition) = composition.upgrade() else {
            return;
        };
        update(|cx| {
            if !quits(&event, cx) {
                window_event(&composition, event, cx);
            }
        });
    }));
}

/// Whether the event is Quit, which the tray menu sends. It quits as the dashboard does:
/// it asks about a draft first.
pub(crate) fn quits(event: &WindowEvent, cx: &mut App) -> bool {
    let quits = matches!(event, WindowEvent::Quit);
    if quits {
        crate::viewer::quit(cx);
    }
    quits
}

fn window_event(composition: &crate::Composition, event: WindowEvent, cx: &mut App) {
    match event {
        WindowEvent::ToggleDashboard => crate::toggle_dashboard(composition, cx),
        WindowEvent::ShowDashboard => crate::show_dashboard(composition, cx),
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
        // `quits` took it.
        WindowEvent::Quit => {}
        WindowEvent::VisibilityChanged => crate::sync_settings_visibility(composition, cx),
    }
}

pub fn update(callback: impl FnOnce(&mut App)) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.update(callback);
    }
}

/// As `update`, after the work that runs now. For a call that can come while
/// GPUI borrows the app, such as from a draw or an input handler.
pub fn later(callback: impl FnOnce(&mut App) + 'static) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.spawn(async move |cx| cx.update(callback)).detach();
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

/// The root of every window. The shell adds what the system does not supply.
pub fn frame(content: AnyElement, kind: &AppWindow, window: &mut Window) -> AnyElement {
    shell().frame(content, kind, window)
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

/// Tells the shell when the dashboard had the focus and lost it.
pub fn observe_dashboard_focus<T: 'static>(window: &mut Window, cx: &mut gpui::Context<T>) {
    // A new window reports no focus before it gets it.
    let mut focused = false;
    cx.observe_window_activation(window, move |_, window, cx| {
        if window.is_window_active() {
            focused = true;
        } else if std::mem::take(&mut focused) {
            shell().dashboard_lost_focus(cx);
        }
    })
    .detach();
}

pub fn palette(window: &gpui::Window) -> Palette {
    Palette::for_window(window.appearance(), appearance().1)
}
