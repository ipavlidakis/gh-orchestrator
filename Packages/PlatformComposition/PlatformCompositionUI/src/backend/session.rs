use super::{
    Auth,
    dashboard::resume_dashboard,
    diagnostics::{stop_diagnostics, watch_diagnostics},
    github_cli,
};
use crate::{dispatch, notifications, platform};
use account_feature_core::CredentialSource;
use gh_backend::{Message, ScopeId, Ticket};
use gpui::App;
use platform_composition_core::{
    dashboard::{Authority, BackendFailure},
    frontend::{BackendStatus, Event},
};
use serde_json::{Value, json};
use std::time::Duration;

pub fn start(composition: &crate::Composition, cx: &mut App) {
    let access = composition.borrow().access;
    if access.oauth_configured || access.uses_cli() {
        session(composition, Auth::Restore, cx);
    } else {
        // The check also reports whether this build should restore a GitHub CLI session.
        github_cli::check_github_cli(composition, cx);
    }
}

pub fn sign_in(composition: &crate::Composition, cx: &mut App) {
    let ready = {
        let shell = composition.borrow();
        shell.access.oauth_configured && shell.backend.auth.is_none()
    };
    if ready {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::Authorizing {
                user_code: String::new(),
                verification_url: String::new(),
            }),
            cx,
        );
        session(composition, Auth::SignIn, cx);
    }
}

pub fn cancel_sign_in(composition: &crate::Composition, _cx: &mut App) {
    let backend = &mut composition.borrow_mut().backend;
    if let Some((id, Auth::SignIn)) = backend.auth {
        backend.cancel(id);
        backend.auth = Some((id, Auth::Cancelling));
    }
}

pub fn sign_out(composition: &crate::Composition, cx: &mut App) {
    if composition.borrow().backend.auth.is_none() {
        notifications::activate(None);
        session(composition, Auth::SignOut, cx);
    }
}

pub(super) fn session(composition: &crate::Composition, action: Auth, cx: &mut App) {
    let tag = match action {
        Auth::Restore => "status",
        Auth::SignIn => "authorize",
        Auth::GitHubCli => "connectGitHubCLI",
        Auth::SignOut => "signOut",
        Auth::Cancelling => return,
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
    if let Message::Prompt(prompt) = message {
        if action == Auth::SignIn
            && let (Some(code), Some(url)) =
                (prompt["code"].as_str(), prompt["verificationURL"].as_str())
        {
            dispatch(
                composition,
                Event::BackendChanged(BackendStatus::Authorizing {
                    user_code: code.to_owned(),
                    verification_url: url.to_owned(),
                }),
                cx,
            );
            platform::open_url(url);
        }
        return;
    }

    composition.borrow_mut().backend.auth = None;
    if matches!(message, Message::Failure(_))
        && github_cli::finish_failure(composition, action, failure.as_ref(), cx)
    {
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
            shell.access.source = github_cli::source(&success.reply);
            if shell.access.uses_cli() {
                shell.access.cli = None;
            }
            BackendStatus::Ready(Authority(authority.into_bytes()))
        }
        Message::Success(_) if action == Auth::SignOut && shell.access.uses_cli() => {
            // Disconnecting returns to the saved OAuth session, if one exists.
            shell.access.source = CredentialSource::OAuth;
            shell.account = None;
            drop(shell);
            dispatch(
                composition,
                Event::BackendChanged(BackendStatus::SignedOut),
                cx,
            );
            stop_diagnostics(composition, cx);
            start(composition, cx);
            return;
        }
        Message::Success(_) if action == Auth::SignOut => BackendStatus::SignedOut,
        Message::Success(_) => {
            // A cancellation can race the trusted store's publication receipt. Re-read the
            // verified session and display what actually committed.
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
        Message::Prompt(_) => unreachable!(),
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
        github_cli::check_first(composition, cx);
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
