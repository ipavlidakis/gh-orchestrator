#![cfg(target_os = "macos")]
#![forbid(unsafe_code)]

mod account;
mod backend;
mod clock;
#[cfg(feature = "render-fixture")]
mod control_gallery;
mod dashboard;
mod failure;
#[cfg(feature = "render-fixture")]
mod fixture;
mod notifications;
mod platform;
mod settings;
mod storage;
mod updater;
mod viewer;
use gh_backend::dashboard as wire;

use gh_design_system::{BackTab, Press, Tab};
use gh_rust_frontend::frontend::{Effect, Event, Frontend};
use gpui::{
    App, AppContext, Bounds, Global, KeyBinding, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, px, size,
};
use std::path::PathBuf;
use std::sync::Arc;

const DASHBOARD_WIDTH: f32 = 440.;
const DASHBOARD_LIMIT: f32 = 620.;

use dashboard_feature_ui::Dismiss;

struct Shell {
    frontend: Frontend,
    backend: backend::Backend,
    account: Option<String>,
    diagnostics: Vec<wire::Diagnostic>,
    settings_path: PathBuf,
    settings_storage: Arc<dyn gh_platform::Storage>,
    settings_read_error: Option<String>,
    dashboard: Option<WindowHandle<dashboard::Dashboard>>,
    settings: Option<WindowHandle<settings::Settings>>,
    opening_settings: bool,
    notification_permission: settings::notifications::Permission,
    dashboard_height: f32,
    dashboard_updated_at_ms: Option<i64>,
    #[cfg(feature = "render-fixture")]
    synthetic: bool,
}

impl Global for Shell {}

#[cfg(feature = "render-fixture")]
impl Shell {
    fn synthetic_fixture(cx: &App) -> bool {
        cx.global::<Self>().synthetic
            || std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY").is_some()
    }
}

gh_platform_macos::export_frontend_entry!(run);

fn run(host: u64, configured: bool, path: PathBuf) {
    gh_design_system::set_icon_source(&platform::Symbols);
    gpui_platform::application().run(move |cx| {
        let settings_storage = Arc::new(gh_platform_macos::FileStorage);
        let (document, settings_read_error) = storage::load(settings_storage.as_ref(), &path);
        cx.set_global(Shell {
            frontend: Frontend::new(document),
            backend: backend::Backend::new(
                Box::new(gh_backend_macos::MacBackend::new(host)),
                configured,
            ),
            account: None,
            diagnostics: Vec::new(),
            settings_path: path,
            settings_storage,
            settings_read_error,
            dashboard: None,
            settings: None,
            opening_settings: false,
            notification_permission: settings::notifications::Permission::default(),
            dashboard_height: 152.,
            dashboard_updated_at_ms: None,
            #[cfg(feature = "render-fixture")]
            synthetic: host == 0,
        });
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("shift-tab", BackTab, None),
            KeyBinding::new("enter", Press, None),
            KeyBinding::new("space", Press, None),
            KeyBinding::new("escape", Dismiss, None),
        ]);
        gh_design_system_macos::install_edit_menu(cx);
        platform::install_services(Box::new(gh_platform_macos::MacPlatform));
        #[cfg(feature = "render-fixture")]
        if host == 0 && std::env::var_os("GHO_FRONTEND_CONTROL_GALLERY").is_some() {
            control_gallery::run(cx);
            return;
        }
        platform::install(cx);
        viewer::install(cx);
        notifications::install();
        platform::set_dock(cx.global::<Shell>().frontend.dock_visible());
        updater::start(
            cx.global::<Shell>()
                .frontend
                .settings()
                .automatically_check_for_updates,
            cx,
        );
        cx.on_app_quit(|cx| {
            cx.global::<Shell>().backend.shutdown();
            updater::stop(cx);
            async {}
        })
        .detach();
        #[cfg(feature = "render-fixture")]
        if host == 0 {
            fixture::start(cx);
            open_dashboard(cx);
            return;
        }
        #[cfg(feature = "render-fixture")]
        if std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY").is_some() {
            fixture::start_driver(cx);
        }
        backend::start(cx);
        open_dashboard(cx);
    });
}

fn window_options(title: Option<&str>, width: f32, height: f32, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: title.map(|title| TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        show: false,
        focus: false,
        ..Default::default()
    }
}

fn open_dashboard(cx: &mut App) {
    let mut options = window_options(
        None,
        DASHBOARD_WIDTH,
        cx.global::<Shell>().dashboard_height,
        cx,
    );
    options.kind = WindowKind::PopUp;
    options.is_movable = false;
    options.is_resizable = false;
    options.is_minimizable = false;
    options.window_background = WindowBackgroundAppearance::Blurred;
    let open = cx.open_window(options, |window, cx| {
        platform::watch(window, true);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            dashboard::Dashboard::new(focus)
        })
    });
    cx.spawn(async move |cx| {
        if let Ok(handle) = open.await {
            cx.update(|cx| cx.global_mut::<Shell>().dashboard = Some(handle));
        }
    })
    .detach();
}

fn toggle_dashboard(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let height = shell.dashboard_height;
    if let Some(window) = shell.dashboard {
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
        dispatch(Event::DashboardVisibility(visible), cx);
    }
}

fn dismiss_dashboard(restore_focus: bool, cx: &mut App) {
    if let Some(handle) = cx.global::<Shell>().dashboard {
        handle
            .update(cx, |view, window, cx| {
                platform::dashboard(window, false, 0., restore_focus);
                view.close_menu(cx);
            })
            .ok();
    }
    dispatch(Event::DashboardVisibility(false), cx);
}

fn resize_dashboard(height: f32, window: &mut gpui::Window, cx: &mut App) {
    let height = height.ceil().clamp(100., DASHBOARD_LIMIT);
    let shell = cx.global_mut::<Shell>();
    if shell.dashboard_height != height {
        shell.dashboard_height = height;
        platform::resize_dashboard(window, height);
    }
}

fn show_settings(cx: &mut App) {
    if cx.global::<Shell>().opening_settings {
        return;
    }
    if let Some(handle) = cx.global::<Shell>().settings
        && handle
            .update(cx, |_, window, _| platform::show_settings(window))
            .is_ok()
    {
        focus_settings(handle, cx);
        return;
    }
    let options = window_options(Some("GHOrchestrator Settings"), 820., 620., cx);
    cx.global_mut::<Shell>().opening_settings = true;
    let open = cx.open_window(options, |window, cx| {
        platform::watch(window, false);
        cx.new(|cx| settings::Settings::new(cx.focus_handle()))
    });
    cx.spawn(async move |cx| {
        let window = open.await.ok();
        cx.update(|cx| {
            let shell = cx.global_mut::<Shell>();
            shell.opening_settings = false;
            shell.settings = window;
            if let Some(handle) = window {
                handle
                    .update(cx, |_, window, _| platform::show_settings(window))
                    .ok();
                focus_settings(handle, cx);
            }
        });
    })
    .detach();
}

fn focus_settings(handle: WindowHandle<settings::Settings>, cx: &mut App) {
    sync_settings_visibility(cx);
    handle
        .update(cx, |view, window, cx| {
            platform::activate_settings(window);
            view.focus(window, cx);
        })
        .ok();
}

fn sync_settings_visibility(cx: &mut App) {
    let visible = cx
        .global::<Shell>()
        .settings
        .and_then(|handle| {
            handle
                .update(cx, |_, window, _| platform::visible(window))
                .ok()
        })
        .unwrap_or(false);
    let count = usize::from(visible) + viewer::window_count(cx);
    dispatch(Event::UtilityWindowsVisible(count), cx);
}

fn dispatch(event: Event, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let previous_login = shell.frontend.settings().start_at_login;
    let previous_updates = shell.frontend.settings().automatically_check_for_updates;
    let previous_settings =
        matches!(event, Event::ChangeSettings(_)).then(|| shell.frontend.settings().clone());
    let session_changed = matches!(event, Event::BackendChanged(_));
    let previous_backend = session_changed.then(|| shell.frontend.backend_status().clone());
    let previous_revision = shell.frontend.dashboard().revision();
    let effects = shell.frontend.dispatch(event);
    let dashboard = shell.frontend.dashboard();
    if !dashboard.has_snapshot() {
        shell.dashboard_updated_at_ms = None;
    } else if dashboard.revision() != previous_revision {
        shell.dashboard_updated_at_ms = Some(clock::now_ms());
    }
    let login = shell.frontend.settings().start_at_login;
    let updates = shell.frontend.settings().automatically_check_for_updates;
    if previous_login != login {
        platform::set_login(login);
    }
    if previous_updates != updates {
        updater::set_automatic(updates, cx);
    }
    if let Some(previous) = previous_settings
        && backend::record_notification_settings(&previous, cx)
        && !effects
            .iter()
            .any(|effect| matches!(effect, Effect::WatchDashboard { .. }))
    {
        backend::reconfigure_notifications(cx);
    }
    if let Some(previous) = previous_backend {
        settings::notification_session_changed(previous, cx);
    }
    for effect in effects {
        #[cfg(feature = "render-fixture")]
        if cx.global::<Shell>().synthetic && fixture::apply(&effect, cx) {
            continue;
        }
        match effect {
            Effect::WatchDashboard {
                scope,
                search_limit,
                polling_seconds,
            } => backend::watch(scope, search_limit, polling_seconds, cx),
            Effect::StopDashboard(scope) => backend::stop(scope, cx),
            Effect::RefreshDashboard { id, scope } => backend::refresh(id, scope, cx),
            Effect::ReadChecks {
                id,
                scope,
                reference,
                check_limit,
            } => backend::checks(id, scope, reference, check_limit, cx),
            Effect::Cancel(id) => backend::cancel(id, cx),
            Effect::SaveSettings { id, json, .. } => storage::save(id, json, cx),
            Effect::OpenBrowser(url) => platform::open_url(&url),
            Effect::OpenViewer { original_url, .. } => viewer::route(&original_url, cx),
            Effect::DismissDashboard => {
                if let Some(handle) = cx.global::<Shell>().dashboard {
                    handle
                        .update(cx, |view, window, cx| {
                            platform::dashboard(window, false, 0., false);
                            view.close_menu(cx);
                        })
                        .ok();
                }
            }
            Effect::ShowSettings => show_settings(cx),
            Effect::SetDockVisible(visible) => platform::set_dock(visible),
        }
    }
    if session_changed {
        viewer::session_changed(cx);
    }
    cx.refresh_windows();
}
