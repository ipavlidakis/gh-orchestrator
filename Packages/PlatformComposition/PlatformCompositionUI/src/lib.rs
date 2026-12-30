#![forbid(unsafe_code)]

mod backend;
mod clock;
#[cfg(feature = "render-fixture")]
mod control_gallery;
mod dashboard;
mod failure;
#[cfg(feature = "render-fixture")]
mod fixture;
mod keys;
mod platform;
mod settings;
mod shell;
mod storage;

#[cfg(target_os = "macos")]
mod notifications;
#[cfg(target_os = "macos")]
mod shell_macos;
#[cfg(target_os = "macos")]
mod updater;
mod viewer;

// Stand-ins for what only macOS has for now.
#[cfg(not(target_os = "macos"))]
#[path = "absent/notifications.rs"]
mod notifications;
#[cfg(not(target_os = "macos"))]
#[path = "absent/updater.rs"]
mod updater;

use gh_backend::dashboard as wire;
pub use shell::{AppWindow, SettingsSidebar, ShellHost, WindowEvent};

use gh_design_system::{WindowChrome, family};
use gpui::{
    App, AppContext, Bounds, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, px, size,
};
use platform_composition_core::frontend::{Effect, Event, Frontend};
use std::sync::Arc;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

const DASHBOARD_WIDTH: f32 = dashboard_feature_ui::WIDTH;
const DASHBOARD_LIMIT: f32 = 620.;

use pull_request_feature_ui::RefreshPullRequest;

struct CompositionState {
    frontend: Frontend,
    backend: backend::Backend,
    account: Option<String>,
    cli_failure: Option<account_feature_core::GitHubCliFailure>,
    diagnostics: Vec<wire::Diagnostic>,
    app_timeline: gh_backend::support::AppTimeline,
    settings_path: PathBuf,
    settings_storage: Arc<dyn gh_platform::Storage>,
    settings_read_error: Option<String>,
    dashboard: Option<WindowHandle<dashboard::Dashboard>>,
    opening_dashboard: bool,
    settings: Option<WindowHandle<settings::Settings>>,
    opening_settings: bool,
    notification_permission: settings::notifications::Permission,
    dashboard_height: f32,
    #[cfg(feature = "render-fixture")]
    synthetic: bool,
}

type Composition = Rc<RefCell<CompositionState>>;

#[cfg(test)]
impl CompositionState {
    /// A composition with no window and no account.
    fn test(
        document: platform_composition_core::settings::SettingsDocument,
        backend: backend::Backend,
        settings_storage: Arc<dyn gh_platform::Storage>,
    ) -> Self {
        Self {
            frontend: Frontend::new(document),
            backend,
            account: None,
            cli_failure: None,
            diagnostics: Vec::new(),
            app_timeline: gh_backend::support::AppTimeline::default(),
            settings_path: PathBuf::new(),
            settings_storage,
            settings_read_error: None,
            dashboard: None,
            opening_dashboard: false,
            settings: None,
            opening_settings: false,
            notification_permission: settings::notifications::Permission::default(),
            dashboard_height: 152.,
            #[cfg(feature = "render-fixture")]
            synthetic: true,
        }
    }
}

pub struct Adapters {
    pub backend: Box<dyn gh_backend::Backend>,
    pub platform: Box<dyn gh_platform::Platform>,
    pub storage: Arc<dyn gh_platform::Storage>,
}

/// Ends the app on a panic, as `panic = "abort"` does. The release profile unwinds only for the
/// lexers of the diff, which come from another project and must not end the app.
pub fn end_on_panic() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        report(panic);
        if !pull_request_feature_ui::is_styling() {
            std::process::abort();
        }
    }));
}

/// Starts the app with the shell of macOS.
#[cfg(target_os = "macos")]
pub fn start(cx: &mut App, adapters: Adapters, path: PathBuf, synthetic: bool) {
    start_with(cx, adapters, &shell_macos::MacShell, path, synthetic);
}

pub fn start_with(
    cx: &mut App,
    adapters: Adapters,
    shell: &'static dyn ShellHost,
    path: PathBuf,
    _synthetic: bool,
) {
    platform::install_shell(shell);
    gh_design_system::set_icon_source(shell.icons());
    let (document, settings_read_error) = storage::load(adapters.storage.as_ref(), &path);
    let composition = &Rc::new_cyclic(|weak| {
        RefCell::new(CompositionState {
            frontend: Frontend::new(document),
            backend: backend::Backend::new(weak.clone(), adapters.backend),
            account: None,
            cli_failure: None,
            diagnostics: Vec::new(),
            app_timeline: gh_backend::support::AppTimeline::default(),
            settings_path: path,
            settings_storage: adapters.storage,
            settings_read_error,
            dashboard: None,
            opening_dashboard: false,
            settings: None,
            opening_settings: false,
            notification_permission: settings::notifications::Permission::default(),
            dashboard_height: 152.,
            #[cfg(feature = "render-fixture")]
            synthetic: _synthetic,
        })
    });
    keys::bind(!cfg!(target_os = "macos"), cx);
    family::choose(cx);
    if cfg!(target_os = "linux") {
        // The capture check reads this line, to see that bold text is drawn.
        let (regular, bold) = family::sans_widths(cx);
        println!("sans: {}, regular {regular}, bold {bold}", family::sans());
    }
    platform::install_services(adapters.platform);
    shell.install_menus(
        vec![
            gpui::Menu::new("View").items([gpui::MenuItem::action("Refresh", RefreshPullRequest)]),
        ],
        cx,
    );
    #[cfg(feature = "render-fixture")]
    if _synthetic && std::env::var_os("GHO_FRONTEND_CONTROL_GALLERY").is_some() {
        control_gallery::run(cx);
        return;
    }
    platform::install(composition, cx);
    viewer::install(composition, cx);
    notifications::install(composition);
    platform::set_dock(composition.borrow().frontend.dock_visible());
    updater::start(
        composition
            .borrow()
            .frontend
            .settings()
            .automatically_check_for_updates,
        _synthetic,
        cx,
    );
    let lifetime = composition.clone();
    cx.on_app_quit(move |cx| {
        lifetime.borrow().backend.shutdown();
        updater::stop(cx);
        async {}
    })
    .detach();
    #[cfg(feature = "render-fixture")]
    if _synthetic {
        fixture::start(composition, cx);
        open_dashboard(composition, cx);
        return;
    }
    #[cfg(feature = "render-fixture")]
    if std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY").is_some() {
        fixture::start_driver(composition, cx);
    }
    backend::start(composition, cx);
    if shell.opens_dashboard_at_start() {
        open_dashboard(composition, cx);
    }
}

fn window_options(title: Option<&str>, width: f32, height: f32, cx: &App) -> WindowOptions {
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: None,
        show: false,
        focus: false,
        ..Default::default()
    };
    if let Some(title) = title {
        WindowChrome::configure(&mut options, title);
    }
    options
}

fn open_dashboard(composition: &crate::Composition, cx: &mut App) {
    // A second click can arrive before the first window exists.
    if std::mem::replace(&mut composition.borrow_mut().opening_dashboard, true) {
        return;
    }
    let mut options = window_options(
        None,
        DASHBOARD_WIDTH,
        composition.borrow().dashboard_height,
        cx,
    );
    options.kind = WindowKind::PopUp;
    options.is_movable = false;
    options.is_resizable = false;
    options.is_minimizable = false;
    options.window_background = WindowBackgroundAppearance::Blurred;
    platform::shell().window_options(&mut options, &AppWindow::Dashboard);
    let shown = options.show;
    let window_composition = composition.clone();
    let open = cx.open_window(options, move |window, cx| {
        platform::observe_appearance(window);
        platform::watch(window, &AppWindow::Dashboard, cx);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            platform::observe_dashboard_focus(window, cx);
            dashboard::Dashboard::new(focus, dashboard::DashboardHost(window_composition))
        })
    });
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        let window = open.await;
        cx.update(|cx| {
            composition.borrow_mut().opening_dashboard = false;
            if let Ok(handle) = window {
                composition.borrow_mut().dashboard = Some(handle);
                platform::shell().dashboard_opened(cx);
                if shown {
                    dispatch(&composition, Event::DashboardVisibility(true), cx);
                }
            }
        });
    })
    .detach();
}

fn toggle_dashboard(composition: &crate::Composition, cx: &mut App) {
    change_dashboard(composition, true, cx);
}

fn show_dashboard(composition: &crate::Composition, cx: &mut App) {
    change_dashboard(composition, false, cx);
}

/// Shows the dashboard, or with `hides` puts a shown one away.
fn change_dashboard(composition: &crate::Composition, hides: bool, cx: &mut App) {
    let (height, handle) = {
        let state = composition.borrow();
        (state.dashboard_height, state.dashboard)
    };
    let Some(window) = handle else {
        open_dashboard(composition, cx);
        return;
    };
    let toggled = window.update(cx, |view, window, cx| {
        if hides && platform::visible(window) {
            hide_dashboard(composition, view, height, true, window, cx);
            false
        } else {
            view.reset_focus(window, cx);
            platform::dashboard(window, true, height, false)
        }
    });
    match toggled {
        Ok(visible) => dispatch(composition, Event::DashboardVisibility(visible), cx),
        // The system closed the window behind the back of the app.
        Err(_) => {
            composition.borrow_mut().dashboard = None;
            open_dashboard(composition, cx);
        }
    }
}

/// Puts a shown dashboard away, as far as the system can.
fn hide_dashboard(
    composition: &crate::Composition,
    view: &mut dashboard::Dashboard,
    height: f32,
    restore_focus: bool,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<dashboard::Dashboard>,
) {
    platform::dashboard(window, false, height, restore_focus);
    view.close_menu(cx);
    if !platform::shell().keeps_hidden_dashboard() {
        composition.borrow_mut().dashboard = None;
        window.remove_window();
    }
}

fn dismiss_dashboard(composition: &crate::Composition, restore_focus: bool, cx: &mut App) {
    if !platform::shell().can_dismiss_dashboard() {
        return;
    }
    close_dashboard(composition, restore_focus, cx);
    dispatch(composition, Event::DashboardVisibility(false), cx);
}

fn close_dashboard(composition: &crate::Composition, restore_focus: bool, cx: &mut App) {
    let handle = composition.borrow().dashboard;
    if let Some(handle) = handle
        && handle
            .update(cx, |view, window, cx| {
                hide_dashboard(composition, view, 0., restore_focus, window, cx);
            })
            .is_err()
    {
        composition.borrow_mut().dashboard = None;
    }
}

fn resize_dashboard(
    composition: &crate::Composition,
    height: f32,
    window: &mut gpui::Window,
    _cx: &mut App,
) {
    let height = height.ceil().clamp(100., DASHBOARD_LIMIT);
    let mut shell = composition.borrow_mut();
    if shell.dashboard_height != height {
        shell.dashboard_height = height;
        drop(shell);
        platform::resize_dashboard(window, height);
    }
}

fn show_settings(composition: &crate::Composition, cx: &mut App) {
    if composition.borrow().opening_settings {
        return;
    }
    let handle = composition.borrow().settings;
    if let Some(handle) = handle
        && handle
            .update(cx, |_, window, _| platform::show_settings(window))
            .is_ok()
    {
        focus_settings(composition, handle, cx);
        return;
    }
    let mut options = window_options(Some("GHOrchestrator Settings"), 820., 620., cx);
    platform::shell().window_options(&mut options, &AppWindow::Settings);
    composition.borrow_mut().opening_settings = true;
    let window_composition = composition.clone();
    let open = cx.open_window(options, move |window, cx| {
        platform::observe_appearance(window);
        platform::watch(window, &AppWindow::Settings, cx);
        cx.new(|cx| settings::Settings::new(window, cx, window_composition))
    });
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        let window = open.await.ok();
        cx.update(|cx| {
            let mut shell = composition.borrow_mut();
            shell.opening_settings = false;
            shell.settings = window;
            drop(shell);
            if let Some(handle) = window {
                handle
                    .update(cx, |_, window, _| platform::show_settings(window))
                    .ok();
                focus_settings(&composition, handle, cx);
            }
        });
    })
    .detach();
}

fn focus_settings(
    composition: &crate::Composition,
    handle: WindowHandle<settings::Settings>,
    cx: &mut App,
) {
    sync_settings_visibility(composition, cx);
    handle
        .update(cx, |view, window, cx| {
            platform::activate_settings(window);
            view.update_notification_toolbar(window);
            view.read_login();
            view.focus(window, cx);
        })
        .ok();
}

fn sync_settings_visibility(composition: &crate::Composition, cx: &mut App) {
    let handle = composition.borrow().settings;
    let visible = handle
        .and_then(|handle| {
            handle
                .update(cx, |_, window, _| platform::visible(window))
                .ok()
        })
        .unwrap_or(false);
    let count = usize::from(visible) + viewer::window_count(cx);
    dispatch(composition, Event::UtilityWindowsVisible(count), cx);
}

fn dispatch(composition: &crate::Composition, event: Event, cx: &mut App) {
    let mut shell = composition.borrow_mut();
    let previous_login = shell.frontend.settings().start_at_login;
    let previous_updates = shell.frontend.settings().automatically_check_for_updates;
    let previous_settings =
        matches!(event, Event::ChangeSettings(_)).then(|| shell.frontend.settings().clone());
    let session_changed = matches!(event, Event::BackendChanged(_));
    let previous_backend = session_changed.then(|| shell.frontend.backend_status().clone());
    let effects = shell.frontend.dispatch(event);
    let login = shell.frontend.settings().start_at_login;
    let updates = shell.frontend.settings().automatically_check_for_updates;
    drop(shell);
    if previous_login != login {
        platform::set_login(login);
    }
    if previous_updates != updates {
        updater::set_automatic(updates, cx);
    }
    if let Some(previous) = previous_settings
        && backend::record_notification_settings(composition, &previous, cx)
        && !effects
            .iter()
            .any(|effect| matches!(effect, Effect::WatchDashboard { .. }))
    {
        backend::reconfigure_notifications(composition, cx);
    }
    if let Some(previous) = previous_backend {
        settings::notification_session_changed(composition, previous, cx);
    }
    for effect in effects {
        #[cfg(feature = "render-fixture")]
        {
            let synthetic = composition.borrow().synthetic;
            if synthetic && fixture::apply(composition, &effect, cx) {
                continue;
            }
        }
        match effect {
            Effect::WatchDashboard {
                scope,
                search_limit,
                polling_seconds,
            } => backend::watch(composition, scope, search_limit, polling_seconds, cx),
            Effect::StopDashboard(scope) => backend::stop(composition, scope, cx),
            Effect::RefreshDashboard { id, scope } => backend::refresh(composition, id, scope, cx),
            Effect::Cancel(id) => backend::cancel(composition, id, cx),
            Effect::SaveSettings { id, json, .. } => storage::save(composition, id, json, cx),
            Effect::OpenBrowser(url) => platform::open_url(&url),
            Effect::OpenViewer { original_url, .. } => {
                viewer::route(composition, &original_url, cx)
            }
            Effect::DismissDashboard => {
                if platform::shell().can_dismiss_dashboard() {
                    close_dashboard(composition, false, cx);
                }
            }
            Effect::ShowSettings => show_settings(composition, cx),
            Effect::SetDockVisible(visible) => platform::set_dock(visible),
        }
    }
    if session_changed {
        viewer::session_changed(composition, cx);
    }
    cx.refresh_windows();
}
