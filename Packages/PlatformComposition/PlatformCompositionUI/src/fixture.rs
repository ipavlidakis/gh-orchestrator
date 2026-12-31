mod dashboard_data;
mod dashboard_warning;
mod grouped_lists;
mod settings;

use crate::{clock::now_ms, dispatch, platform};
use dashboard_data::snapshot;
use gh_platform_macos::fixture as native;
use gpui::{App, Window};
use platform_composition_core::{
    dashboard::{
        Authority, BackendFailure, CheckTally, CheckVerdict, DashboardReference, DashboardRow,
        DashboardScope, DashboardSnapshot, DashboardStatus, Mergeability, PullRequestAddress,
        PullRequestLabel, ReviewVerdict,
    },
    frontend::{BackendStatus, Effect, Event},
    settings::{Category, Repository, SettingsChange},
};
use std::io::{self, BufRead};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

static RECOVER_NEXT_REFRESH: AtomicBool = AtomicBool::new(false);
static SNAPSHOT_SEQUENCE: AtomicU64 = AtomicU64::new(1);
thread_local! {
    static LAST_SCOPE: std::cell::Cell<Option<DashboardScope>> = const { std::cell::Cell::new(None) };
}

pub fn start(composition: &crate::Composition, cx: &mut App) {
    composition.borrow_mut().account = Some("fixture-maintainer".into());
    dispatch(
        composition,
        Event::BackendChanged(BackendStatus::Ready(Authority([1; 16]))),
        cx,
    );
    start_driver(composition, cx);
}

pub fn start_driver(composition: &crate::Composition, cx: &App) {
    let composition = composition.clone();
    commands(cx, move |command, cx| drive(&composition, command, cx));
}

pub(super) fn commands(cx: &App, mut handle: impl FnMut(&str, &mut App) + 'static) {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
            match receive.try_recv() {
                Ok(command) => cx.update(|cx| handle(&command, cx)),
                Err(std::sync::mpsc::TryRecvError::Empty) => (),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
            }
        }
    })
    .detach();
}

fn drive(composition: &crate::Composition, command: &str, cx: &mut App) {
    let synthetic = composition.borrow().synthetic;
    let command = command.trim_end();
    if settings::account_command(composition, command, cx) {
        return;
    }
    if synthetic
        && (grouped_lists::command(command, cx)
            || settings::command(composition, command, cx)
            || dashboard_warning::command(composition, command, cx))
    {
        return;
    }
    let loopback_viewer_control = matches!(
        command,
        "viewer-minimum-size"
            | "viewer-refresh"
            | "viewer-report"
            | "viewer-capture"
            | "viewer-close"
    ) || command
        .starts_with("viewer-open https://github.com/fixture/project/pull/1")
        || command.starts_with("viewer-click ")
        || command.starts_with("viewer-key ");
    if (synthetic || loopback_viewer_control)
        && crate::viewer::fixture::command(composition, command, cx)
    {
        return;
    }
    if let Some(query) = command.strip_prefix("notification-search ") {
        crate::settings::notification_event(
            composition,
            notifications_feature_macos::Event::Search(query),
            cx,
        );
        return;
    }
    if let Some(choose) = command.strip_prefix("windows-menu") {
        let choose = choose.trim();
        native::windows_menu((!choose.is_empty()).then_some(choose));
        return;
    }
    let fields = command.split_whitespace().collect::<Vec<_>>();
    if synthetic
        && let ["graphql-quota", remaining] = fields.as_slice()
        && let Ok(remaining) = remaining.parse()
    {
        composition.borrow_mut().diagnostics = vec![crate::wire::Diagnostic {
            id: "fixture-graphql".into(),
            method: "POST".into(),
            endpoint: "https://api.github.com/graphql".into(),
            status: Some(200),
            operation: Some("Dashboard fixture".into()),
            error_message: None,
            rate_limit: Some(crate::wire::RateLimit {
                resource: "graphql".into(),
                remaining,
            }),
        }];
        cx.refresh_windows();
        return;
    }
    if let ["click", role @ ("dashboard" | "settings"), x, y] = fields.as_slice()
        && let (Ok(x), Ok(y)) = (x.parse::<f64>(), y.parse::<f64>())
    {
        native::click(*role == "dashboard", x, y);
        return;
    }
    match command.trim() {
        "status" => native::status(),
        "notifications-pane" => crate::settings::fixture_select(
            composition,
            settings_feature_core::Pane::Notifications,
            cx,
        ),
        "notification-probe" => native::notification_probe(),
        "notification-denied" => native::notification_permission(false),
        "notification-allowed" => native::notification_permission(true),
        "settings-shortcut" => native::key(43, 1),
        "tab" => native::key(48, 0),
        "back-tab" => native::key(48, 2),
        "enter" => native::key(36, 0),
        "escape" => native::key(53, 0),
        "focus" => native::focus(),
        "order-out" => {
            let window = composition.borrow().settings;
            if let Some(window) = window {
                window
                    .update(cx, |_, window, _| native::order_out(window))
                    .ok();
            }
        }
        "authored" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::Category(Category::Authored)),
            cx,
        ),
        "review" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::Category(Category::ReviewRequested)),
            cx,
        ),
        "all-open" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::Category(Category::AllOpen)),
            cx,
        ),
        // Holds the listing in its loading state until the next refresh.
        "loading" if synthetic => {
            let scope = LAST_SCOPE.with(std::cell::Cell::get);
            if let Some(scope) = scope {
                dispatch(
                    composition,
                    Event::DashboardUpdate {
                        scope,
                        sequence: SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
                        snapshot: DashboardSnapshot::Loading {
                            last_good: Vec::new(),
                        },
                        refreshed_at_ms: None,
                    },
                    cx,
                );
            }
        }
        "focus-repo" => {
            let repo = composition
                .borrow()
                .frontend
                .available_repositories()
                .into_iter()
                .next();
            dispatch(
                composition,
                Event::ChangeSettings(SettingsChange::Focus(repo)),
                cx,
            );
        }
        "clear-filter" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::Focus(None)),
            cx,
        ),
        "short-poll" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::PollingSeconds(15)),
            cx,
        ),
        "refresh" => dispatch(composition, Event::Refresh, cx),
        "recover-next-refresh" if synthetic => RECOVER_NEXT_REFRESH.store(true, Ordering::Relaxed),
        "report" => report(composition, cx),
        "audit" => native::control(1),
        "disconnect" => native::control(2),
        "replace-helper" => native::control(3),
        "dark" => native::control(4),
        "checks" => {
            let address = composition
                .borrow()
                .frontend
                .visible_rows()
                .first()
                .map(|row| row.address.clone());
            if let Some(address) = address {
                dispatch(composition, Event::OpenChecks(address), cx);
            }
        }
        "open-viewer" => dispatch(
            composition,
            Event::NotificationClicked("https://github.com/fixture/project/pull/1/files".into()),
            cx,
        ),
        "capture" => capture(composition, cx),
        "quit" => cx.quit(),
        _ => {}
    }
}

fn report(composition: &crate::Composition, cx: &mut App) {
    let repository_search = crate::settings::fixture_repository_search(composition, cx);
    let shell = composition.borrow();
    let dashboard = shell.dashboard;
    let settings = shell.settings;
    let dashboard_visible = dashboard
        .and_then(|window| {
            window
                .update(cx, |_, window, _| platform::visible(window))
                .ok()
        })
        .unwrap_or(false);
    let settings_visible = settings
        .and_then(|window| {
            window
                .update(cx, |_, window, _| platform::visible(window))
                .ok()
        })
        .unwrap_or(false);
    let frontend = &composition.borrow().frontend;
    let (state, authority) = match frontend.backend_status() {
        BackendStatus::Starting => ("starting", None),
        BackendStatus::SignedOut => ("signed-out", None),
        BackendStatus::Ready(authority) => ("ready", Some(authority)),
        BackendStatus::Reconnecting(authority) => ("reconnecting", Some(authority)),
        BackendStatus::Failed(_) => ("failed", None),
    };
    let listing = match frontend.dashboard_status() {
        DashboardStatus::Idle => "idle",
        DashboardStatus::Loading => "loading",
        DashboardStatus::Fresh { warnings } if !warnings.is_empty() => "partial",
        DashboardStatus::Fresh { .. } => "fresh",
        DashboardStatus::Failed(BackendFailure::RateLimited { .. }) => "rate-limited",
        DashboardStatus::Failed(_) => "failed",
    };
    let rows = frontend
        .visible_rows()
        .into_iter()
        .map(|row| format!("{}#{}", row.address.repository.id(), row.address.number))
        .collect::<Vec<_>>();
    eprintln!(
        "loopback state {}",
        serde_json::json!({
            "backend": state, "listing": listing, "rows": rows,
            "dashboardRefreshedAtMs": frontend.dashboard().refreshed_at_ms(),
            "authority": authority.map(|authority| uuid::Uuid::from_bytes(authority.0)),
            "category": match frontend.settings().category { Category::Authored => "authored", Category::ReviewRequested => "reviewRequested", Category::AllOpen => "all" },
            "cli": shell.cli_failure.map(|failure| format!("{failure:?}")), "account": shell.account,
            "diagnostics": shell.diagnostics.iter().map(|record| format!(
                "{} {} {:?} {:?} {:?}", record.method, record.endpoint, record.status, record.operation, record.error_message
            )).collect::<Vec<_>>(),
            "repositorySearch": repository_search,
            "savedRepositories": frontend.settings().repositories.len(),
            "focus": frontend.settings().focus,
            "visible": dashboard_visible,
            "settingsVisible": settings_visible,
            "dockVisible": frontend.dock_visible(),
        })
    );
}

fn capture(composition: &crate::Composition, cx: &mut App) {
    let Some(directory) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY") else {
        return;
    };
    let folder = PathBuf::from(directory);
    let shell = composition.borrow();
    let (dashboard, settings) = (shell.dashboard, shell.settings);
    if let Some(window) = dashboard {
        window
            .update(cx, |_, window, _| {
                capture_window(window, folder.join("dashboard.png"))
            })
            .ok();
    }
    if let Some(window) = settings {
        window
            .update(cx, |_, window, _| {
                capture_window(window, folder.join("settings.png"))
            })
            .ok();
    }
}

pub(super) fn capture_window(window: &Window, path: PathBuf) {
    if !platform::visible(window) {
        return;
    }
    match window.render_to_image() {
        Ok(image) => match image.save(path) {
            Ok(()) => eprintln!("frame captured {}x{}", image.width(), image.height()),
            Err(error) => eprintln!("frame could not be written: {error}"),
        },
        Err(error) => eprintln!("frame capture failed: {error}"),
    }
}

pub fn apply(composition: &crate::Composition, effect: &Effect, cx: &mut App) -> bool {
    match effect {
        Effect::WatchDashboard { scope, .. } => {
            if std::env::var_os("GHO_FRONTEND_VIEWER_ONLY").is_some() {
                return true;
            }
            let scope = *scope;
            LAST_SCOPE.with(|last| last.set(Some(scope)));
            let composition = composition.clone();
            cx.defer(move |cx| {
                dispatch(
                    &composition,
                    Event::DashboardUpdate {
                        scope,
                        sequence: SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
                        snapshot: snapshot(scope),
                        refreshed_at_ms: Some(now_ms() - 72_000),
                    },
                    cx,
                )
            });
        }
        Effect::StopDashboard(_) | Effect::Cancel(_) => (),
        Effect::RefreshDashboard { id, scope } => {
            let (id, scope) = (*id, *scope);
            let composition = composition.clone();
            cx.defer(move |cx| {
                let recover = RECOVER_NEXT_REFRESH.swap(false, Ordering::Relaxed);
                dispatch(
                    &composition,
                    Event::RefreshFinished {
                        id,
                        result: if recover {
                            Ok(())
                        } else {
                            Err(BackendFailure::Unavailable)
                        },
                    },
                    cx,
                );
                if recover {
                    dispatch(
                        &composition,
                        Event::DashboardUpdate {
                            scope,
                            sequence: SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
                            snapshot: snapshot(scope),
                            refreshed_at_ms: Some(now_ms()),
                        },
                        cx,
                    );
                }
            });
        }
        Effect::OpenBrowser(url) => eprintln!("browser target {url}"),
        _ => return false,
    }
    true
}
