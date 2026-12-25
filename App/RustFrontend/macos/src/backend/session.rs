use super::{
    Auth,
    dashboard::resume_dashboard,
    diagnostics::{stop_diagnostics, watch_diagnostics},
};
use crate::{Shell, dispatch, notifications, platform};
use gh_backend::{Message, ScopeId, Ticket};
use gh_rust_frontend::{
    dashboard::{Authority, BackendFailure},
    frontend::{BackendStatus, Event},
};
use gpui::App;
use serde_json::{Value, json};
use std::time::Duration;

pub fn start(cx: &mut App) {
    if cx.global::<Shell>().backend.configured {
        session(Auth::Restore, cx);
    } else {
        dispatch(Event::BackendChanged(BackendStatus::NotConfigured), cx);
    }
}

pub fn sign_in(cx: &mut App) {
    let backend = &cx.global::<Shell>().backend;
    if backend.configured && backend.auth.is_none() {
        dispatch(
            Event::BackendChanged(BackendStatus::Authorizing {
                user_code: String::new(),
                verification_url: String::new(),
            }),
            cx,
        );
        session(Auth::SignIn, cx);
    }
}

pub fn cancel_sign_in(cx: &mut App) {
    let backend = &mut cx.global_mut::<Shell>().backend;
    if let Some((id, Auth::SignIn)) = backend.auth {
        backend.cancel(id);
        backend.auth = Some((id, Auth::Cancelling));
    }
}

pub fn sign_out(cx: &mut App) {
    if cx.global::<Shell>().backend.auth.is_none() {
        notifications::activate(None);
        session(Auth::SignOut, cx);
    }
}

fn session(action: Auth, cx: &mut App) {
    let tag = match action {
        Auth::Restore => "status",
        Auth::SignIn => "authorize",
        Auth::SignOut => "signOut",
        Auth::Cancelling => return,
    };
    let backend = &mut cx.global_mut::<Shell>().backend;
    backend.auth = backend
        .submit(ScopeId::ROOT, None, json!({ tag: {} }), session_message)
        .map(|request| (request, action));
    if backend.auth.is_none() {
        dispatch(
            Event::BackendChanged(BackendStatus::Failed(BackendFailure::Unavailable)),
            cx,
        );
    }
}

fn session_message(id: Ticket, message: Message, cx: &mut App) {
    let Some((current, action)) = cx.global::<Shell>().backend.auth else {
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

    let shell = cx.global_mut::<Shell>();
    shell.backend.auth = None;
    let previous = shell.frontend.backend_status().clone();
    let status = match message {
        Message::Success(success) if action == Auth::Restore => {
            let Some(authority) = success.authority else {
                dispatch(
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
        Message::Success(_) if action == Auth::SignOut => BackendStatus::SignedOut,
        Message::Success(_) => {
            // A cancellation can race the trusted store's publication receipt. Re-read the
            // verified session and display what actually committed.
            session(Auth::Restore, cx);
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
                schedule_restore(authority, cx);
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
    dispatch(Event::BackendChanged(status), cx);
    if let Some(scope) = quiet_scope {
        resume_dashboard(scope, cx);
    }
    if matches!(
        cx.global::<Shell>().frontend.backend_status(),
        BackendStatus::Ready(_)
    ) {
        watch_diagnostics(cx);
    } else {
        stop_diagnostics(cx);
    }
}

pub(super) fn schedule_restore(authority: Authority, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(2)).await;
        cx.update(|cx| {
            let shell = cx.global::<Shell>();
            if shell.backend.auth.is_none()
                && shell.frontend.backend_status() == &BackendStatus::Reconnecting(authority)
            {
                session(Auth::Restore, cx);
            }
        });
    })
    .detach();
}
