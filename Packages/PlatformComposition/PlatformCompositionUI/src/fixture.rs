mod dashboard_warning;
mod grouped_lists;
mod settings;

use crate::{clock::now_ms, dispatch, platform};
use gh_platform_macos::fixture as native;
use gpui::{App, Window};
use platform_composition_core::checks::CheckStatus;
use platform_composition_core::{
    dashboard::{
        Authority, BackendFailure, CheckDetails, CheckEntry, CheckState, CheckVerdict,
        DashboardReference, DashboardRow, DashboardScope, DashboardSnapshot, DashboardStatus,
        Mergeability, PullRequestAddress, ReviewVerdict,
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
        "review" => dispatch(
            composition,
            Event::ChangeSettings(SettingsChange::Category(Category::ReviewRequested)),
            cx,
        ),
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
                dispatch(composition, Event::ToggleChecks(address), cx);
            }
        }
        "open-check" => {
            let url = composition
                .borrow()
                .frontend
                .expanded_checks()
                .and_then(|(_, state)| {
                    if let platform_composition_core::dashboard::CheckState::Ready(details) = state
                    {
                        details.entries.first().and_then(|entry| entry.url.clone())
                    } else {
                        None
                    }
                });
            if let Some(url) = url {
                dispatch(composition, Event::OpenGitHub(url), cx);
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
    let checks = match frontend.expanded_checks().map(|(_, state)| state) {
        None | Some(CheckState::Collapsed) => "collapsed",
        Some(CheckState::Loading) => "loading",
        Some(CheckState::Ready(_)) => "ready",
        Some(CheckState::Failed(_)) => "failed",
        Some(CheckState::Stale { .. }) => "stale",
        Some(CheckState::Unavailable) => "unavailable",
    };
    let rows = frontend
        .visible_rows()
        .into_iter()
        .map(|row| format!("{}#{}", row.address.repository.id(), row.address.number))
        .collect::<Vec<_>>();
    eprintln!(
        "loopback state {}",
        serde_json::json!({
            "backend": state, "listing": listing, "checks": checks, "rows": rows,
            "dashboardRefreshedAtMs": frontend.dashboard().refreshed_at_ms(),
            "authority": authority.map(|authority| uuid::Uuid::from_bytes(authority.0)),
            "category": match frontend.settings().category { Category::Authored => "authored", Category::ReviewRequested => "reviewRequested" },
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
        Effect::ReadChecks { id, .. } => {
            let id = *id;
            let composition = composition.clone();
            cx.defer(move |cx| dispatch(&composition, Event::ChecksFinished { id, result: Ok(CheckDetails {
                workflows: Vec::new(),
                entries: vec![CheckEntry {
                    name: "macOS · unit tests".into(),
                    status: CheckStatus::Failed,
                    started_at_ms: Some(now_ms() - 150_000),
                    finished_at_ms: Some(now_ms() - 105_000),
                    context: Some("Build and test".into()),
                    url: Some("https://github.com/octo-labs/workbench/actions/runs/918/attempts/2#step:4:21".into()),
                }],
                is_complete: true,
            }) }, cx));
        }
        Effect::OpenBrowser(url) => eprintln!("browser target {url}"),
        _ => return false,
    }
    true
}

fn repository(name: &str) -> Repository {
    Repository::new("octo-labs", name).expect("fixture repository")
}

fn snapshot(scope: DashboardScope) -> DashboardSnapshot {
    let mut rows = match scope.category {
        Category::Authored => vec![
            pull_request(
                "workbench",
                42,
                "Cache branch metadata for offline review",
                "fixture-maintainer",
                CheckVerdict::Failed,
                ReviewVerdict::Required,
                11,
            ),
            pull_request(
                "desktop-kit",
                17,
                "Respect system appearance for settings",
                "fixture-maintainer",
                CheckVerdict::Passed,
                ReviewVerdict::Approved,
                24,
            ),
        ],
        Category::ReviewRequested => vec![
            pull_request(
                "workbench",
                56,
                "Improve failed-check context in the dashboard",
                "fixture-contributor",
                CheckVerdict::Failed,
                ReviewVerdict::Required,
                7,
            ),
            pull_request(
                "workbench",
                54,
                "Simplify the release artifact inventory",
                "fixture-reviewer",
                CheckVerdict::Pending,
                ReviewVerdict::Required,
                32,
            ),
        ],
    };
    if std::env::var_os("GHO_FRONTEND_DASHBOARD_LONG_LIST").is_some() {
        rows.extend((100..124).map(|number| {
            pull_request(
                "workbench",
                number,
                &format!("Synthetic scroll row {number}"),
                "fixture-maintainer",
                CheckVerdict::Passed,
                ReviewVerdict::Approved,
                24,
            )
        }));
    }
    DashboardSnapshot::Ready {
        rows,
        warnings: dashboard_warning::warnings(),
    }
}

fn pull_request(
    repo: &str,
    number: u64,
    title: &str,
    author: &str,
    verdict: CheckVerdict,
    review: ReviewVerdict,
    age: i64,
) -> DashboardRow {
    let time = now_ms();
    DashboardRow {
        address: PullRequestAddress {
            repository: repository(repo),
            number,
        },
        title: title.into(),
        url: format!("https://github.com/octo-labs/{repo}/pull/{number}"),
        author: Some(author.into()),
        is_draft: false,
        created_at_ms: Some(time - (age + 600) * 60_000),
        updated_at_ms: Some(time - age * 60_000),
        review,
        mergeability: Mergeability::Mergeable,
        verdict,
        reference: Some(DashboardReference([number as u8; 16])),
    }
}
