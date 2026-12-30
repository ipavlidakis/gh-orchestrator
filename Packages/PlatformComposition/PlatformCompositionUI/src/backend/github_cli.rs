use super::{Auth, session::session};
use crate::{dispatch, notifications};
use account_feature_core::GitHubCliFailure;
use gpui::App;
use platform_composition_core::frontend::{BackendStatus, Event};
use serde_json::Value;
use std::time::Duration;

/// Read `gh` again and make its account the session.
pub fn reconnect(composition: &crate::Composition, cx: &mut App) {
    let mut shell = composition.borrow_mut();
    if shell.backend.auth.is_some() {
        return;
    }
    shell.backend.reread_github_cli = false;
    let connected = shell.frontend.backend_status().authority().is_some();
    drop(shell);
    if !connected {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::Starting),
            cx,
        );
    }
    session(composition, Auth::Connect, cx);
}

/// GitHub rejected the session. Read `gh` once more, and stop at a second rejection.
pub(super) fn reread_after_rejection(composition: &crate::Composition, cx: &mut App) -> bool {
    let mut shell = composition.borrow_mut();
    if shell.backend.auth.is_some() {
        return false;
    }
    if std::mem::replace(&mut shell.backend.reread_github_cli, true) {
        shell.cli_failure = Some(GitHubCliFailure::Rejected);
        return false;
    }
    drop(shell);
    dispatch(
        composition,
        Event::BackendChanged(BackendStatus::Starting),
        cx,
    );
    session(composition, Auth::Connect, cx);
    true
}

/// The typed `gh` failure of a session request, if it has one.
pub(super) fn failure(value: Option<&Value>) -> Option<GitHubCliFailure> {
    value?
        .pointer("/gitHubCLI/_0")?
        .as_str()
        .map(GitHubCliFailure::parse)
}

/// `gh` supplied no usable account, so no session remains.
pub(super) fn disconnected(
    composition: &crate::Composition,
    failure: GitHubCliFailure,
    cx: &mut App,
) {
    notifications::activate(composition, None);
    let mut shell = composition.borrow_mut();
    shell.cli_failure = Some(failure);
    shell.account = None;
    drop(shell);
    dispatch(
        composition,
        Event::BackendChanged(BackendStatus::SignedOut),
        cx,
    );
    super::diagnostics::stop_diagnostics(composition, cx);
    if failure == GitHubCliFailure::Unverified {
        retry_verification(composition, cx);
    }
}

/// GitHub could not be reached, for example at login before the network is up.
fn retry_verification(composition: &crate::Composition, cx: &mut App) {
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_secs(60))
            .await;
        cx.update(|cx| {
            let waiting = {
                let shell = composition.borrow();
                shell.backend.auth.is_none()
                    && shell.frontend.backend_status() == &BackendStatus::SignedOut
                    && shell.cli_failure == Some(GitHubCliFailure::Unverified)
            };
            if waiting {
                session(&composition, Auth::Restore, cx);
            }
        });
    })
    .detach();
}
