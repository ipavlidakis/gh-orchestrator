#![forbid(unsafe_code)]

mod backend;
mod clock;
#[cfg(feature = "render-fixture")]
mod control_gallery;
mod dashboard;
mod failure;
#[cfg(feature = "render-fixture")]
mod fixture;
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
#[cfg(target_os = "macos")]
mod viewer;

// Stand-ins for what only macOS has for now.
#[cfg(not(target_os = "macos"))]
#[path = "absent/notifications.rs"]
mod notifications;
#[cfg(not(target_os = "macos"))]
#[path = "absent/updater.rs"]
mod updater;
#[cfg(not(target_os = "macos"))]
#[path = "absent/viewer.rs"]
mod viewer;

use gh_backend::dashboard as wire;
pub use shell::{SettingsSidebar, ShellHost, WindowEvent};

use gh_design_system::{BackTab, Press, Tab, WindowChrome};
use gpui::{
    App, AppContext, Bounds, KeyBinding, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, px, size,
};
use platform_composition_core::frontend::{Effect, Event, Frontend};
use std::sync::Arc;
use std::{cell::RefCell, path::PathBuf, rc::Rc};

const DASHBOARD_WIDTH: f32 = dashboard_feature_ui::WIDTH;
const DASHBOARD_LIMIT: f32 = 620.;

use dashboard_feature_ui::Dismiss;
use pull_request_feature_ui::{
    PICKER, PICKER_RESULTS, PickerApply, PickerCancel, PickerDown, PickerToggle, PickerUp,
    RefreshPullRequest,
};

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
    settings: Option<WindowHandle<settings::Settings>>,
    opening_settings: bool,
    notification_permission: settings::notifications::Permission,
    dashboard_height: f32,
    #[cfg(feature = "render-fixture")]
    synthetic: bool,
}

type Composition = Rc<RefCell<CompositionState>>;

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
            settings: None,
            opening_settings: false,
            notification_permission: settings::notifications::Permission::default(),
            dashboard_height: 152.,
            #[cfg(feature = "render-fixture")]
            synthetic: _synthetic,
        })
    });
    cx.bind_keys([
        KeyBinding::new("tab", Tab, None),
        KeyBinding::new("shift-tab", BackTab, None),
        KeyBinding::new("enter", Press, None),
        KeyBinding::new("space", Press, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("escape", PickerCancel, Some(PICKER)),
        KeyBinding::new("cmd-enter", PickerApply, Some(PICKER)),
        KeyBinding::new("up", PickerUp, Some(PICKER_RESULTS)),
        KeyBinding::new("down", PickerDown, Some(PICKER_RESULTS)),
        KeyBinding::new("enter", PickerToggle, Some(PICKER_RESULTS)),
        KeyBinding::new("cmd-r", RefreshPullRequest, None),
    ]);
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
    open_dashboard(composition, cx);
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
    let window_composition = composition.clone();
    let open = cx.open_window(options, move |window, cx| {
        platform::observe_appearance(window);
        platform::watch(window, true);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            dashboard::Dashboard::new(focus, dashboard::DashboardHost(window_composition))
        })
    });
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        if let Ok(handle) = open.await {
            cx.update(|_| composition.borrow_mut().dashboard = Some(handle));
        }
    })
    .detach();
}

fn toggle_dashboard(composition: &crate::Composition, cx: &mut App) {
    let (height, handle) = {
        let state = composition.borrow();
        (state.dashboard_height, state.dashboard)
    };
    if let Some(window) = handle {
        let visible = window
            .update(cx, |view, window, cx| {
                if platform::visible(window) {
                    platform::dashboard(window, false, height, true);
                    view.close_menu(cx);
                    false
                } else {
                    view.reset_focus(window, cx);
                    platform::dashboard(window, true, height, false)
                }
            })
            .unwrap_or(false);
        dispatch(composition, Event::DashboardVisibility(visible), cx);
    }
}

fn dismiss_dashboard(composition: &crate::Composition, restore_focus: bool, cx: &mut App) {
    let handle = composition.borrow().dashboard;
    if let Some(handle) = handle {
        handle
            .update(cx, |view, window, cx| {
                platform::dashboard(window, false, 0., restore_focus);
                view.close_menu(cx);
            })
            .ok();
    }
    dispatch(composition, Event::DashboardVisibility(false), cx);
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
    let options = window_options(Some("GHOrchestrator Settings"), 820., 620., cx);
    composition.borrow_mut().opening_settings = true;
    let window_composition = composition.clone();
    let open = cx.open_window(options, move |window, cx| {
        platform::observe_appearance(window);
        platform::watch(window, false);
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
                let handle = composition.borrow().dashboard;
                if let Some(handle) = handle {
                    handle
                        .update(cx, |view, window, cx| {
                            platform::dashboard(window, false, 0., false);
                            view.close_menu(cx);
                        })
                        .ok();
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
