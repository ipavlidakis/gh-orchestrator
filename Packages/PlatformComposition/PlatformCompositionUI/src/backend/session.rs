use super::{
    Auth,
    dashboard::resume_dashboard,
    diagnostics::{stop_diagnostics, watch_diagnostics},
    github_cli,
};
use crate::dispatch;
use gh_backend::{Message, ScopeId, Ticket};
use gpui::App;
use platform_composition_core::{
    dashboard::{Authority, BackendFailure},
    frontend::{BackendStatus, Event},
};
use serde_json::{Value, json};
use std::time::Duration;

/// The native host reads `gh` when it has no session yet.
pub fn start(composition: &crate::Composition, cx: &mut App) {
    session(composition, Auth::Restore, cx);
}

pub(super) fn session(composition: &crate::Composition, action: Auth, cx: &mut App) {
    let tag = match action {
        Auth::Restore => "status",
        Auth::Connect => "connectGitHubCLI",
    };
    let mut shell = composition.borrow_mut();
    let backend = &mut shell.backend;
    backend.auth = backend
        .submit_with_failure(ScopeId::ROOT, None, json!({ tag: {} }), session_message)
        .map(|request| (request, action));
    let refused = backend.auth.is_none();
    drop(shell);
    if refused {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::Failed(BackendFailure::Unavailable)),
            cx,
        );
    }
}

fn session_message(
    composition: &crate::Composition,
    id: Ticket,
    message: Message,
    failure: Option<Value>,
    cx: &mut App,
) {
    let Some((current, action)) = composition.borrow().backend.auth else {
        return;
    };
    if id != current {
        return;
    }
    composition.borrow_mut().backend.auth = None;
    if let Some(failure) = github_cli::failure(failure.as_ref()) {
        github_cli::disconnected(composition, failure, cx);
        return;
    }
    let mut shell = composition.borrow_mut();
    let previous = shell.frontend.backend_status().clone();
    let status = match message {
        Message::Success(success) if action == Auth::Restore => {
            let Some(authority) = success.authority else {
                drop(shell);
                dispatch(
                    composition,
                    Event::BackendChanged(BackendStatus::Failed(BackendFailure::Unavailable)),
                    cx,
                );
                return;
            };
            shell.account = success
                .reply
                .pointer("/ready/account")
                .and_then(Value::as_str)
                .map(str::to_owned);
            BackendStatus::Ready(Authority(authority.into_bytes()))
        }
        Message::Success(_) => {
            // Read the verified session and display what actually committed.
            drop(shell);
            session(composition, Auth::Restore, cx);
            return;
        }
        Message::Failure(BackendFailure::AuthenticationRequired | BackendFailure::Cancelled) => {
            BackendStatus::SignedOut
        }
        Message::Failure(error) => {
            if action == Auth::Restore
                && let BackendStatus::Reconnecting(authority) = previous
                && matches!(
                    error,
                    BackendFailure::Unavailable | BackendFailure::StaleReference
                )
            {
                drop(shell);
                schedule_restore(composition, authority, cx);
                return;
            }
            BackendStatus::Failed(error)
        }
    };
    let quiet_scope = match (&previous, &status) {
        (BackendStatus::Reconnecting(old), BackendStatus::Ready(new)) if old == new => {
            shell.backend.dashboard.as_ref().map(|feed| feed.portable)
        }
        _ => None,
    };
    if !matches!(status, BackendStatus::Ready(_)) {
        shell.account = None;
    }
    shell.cli_failure = None;
    drop(shell);
    dispatch(composition, Event::BackendChanged(status), cx);
    if let Some(scope) = quiet_scope {
        resume_dashboard(composition, scope, cx);
    }
    if matches!(
        composition.borrow().frontend.backend_status(),
        BackendStatus::Ready(_)
    ) {
        watch_diagnostics(composition, cx);
    } else {
        stop_diagnostics(composition, cx);
    }
}

pub(super) fn schedule_restore(
    composition: &crate::Composition,
    authority: Authority,
    cx: &mut App,
) {
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(2)).await;
        cx.update(|cx| {
            let waiting = {
                let shell = composition.borrow();
                shell.backend.auth.is_none()
                    && shell.frontend.backend_status() == &BackendStatus::Reconnecting(authority)
            };
            if waiting {
                session(&composition, Auth::Restore, cx);
            }
        });
    })
    .detach();
}
