use super::{Auth, session::session};
use crate::dispatch;
use account_feature_core::{CredentialSource, GitHubCliFailure, GitHubCliStatus};
use gh_backend::{Message, ScopeId};
use gpui::App;
use platform_composition_core::frontend::{BackendStatus, Event};
use serde_json::{Value, json};
use std::time::Duration;

/// Look for a usable login without selecting it.
pub fn check_github_cli(composition: &crate::Composition, cx: &mut App) {
    let mut shell = composition.borrow_mut();
    if shell.backend.auth.is_some() || shell.access.cli == Some(GitHubCliStatus::Checking) {
        return;
    }
    shell.access.cli = Some(GitHubCliStatus::Checking);
    let accepted = shell.backend.submit(
        ScopeId::ROOT,
        None,
        json!({ "checkGitHubCLI": {} }),
        |composition, _, message, cx| checked(composition, message, cx),
    );
    if accepted.is_none() {
        shell.access.cli = None;
    }
    drop(shell);
    cx.refresh_windows();
}

/// Look once per session state, so opening the Account pane does not run `gh` again.
pub fn check_first(composition: &crate::Composition, cx: &mut App) {
    let access = composition.borrow().access;
    #[cfg(feature = "render-fixture")]
    if composition.borrow().synthetic {
        return;
    }
    if access.cli.is_none() && !access.uses_cli() {
        check_github_cli(composition, cx);
    }
}

fn checked(composition: &crate::Composition, message: Message, cx: &mut App) {
    let (status, selected) = match message {
        Message::Success(success) => {
            let reply = &success.reply["gitHubCLI"];
            let status = reply["failure"]
                .as_str()
                .map_or(GitHubCliStatus::Available, |failure| {
                    GitHubCliStatus::Failed(GitHubCliFailure::parse(failure))
                });
            (Some(status), reply["selected"] == true)
        }
        // A session change retired this check.
        _ => (None, false),
    };
    let mut shell = composition.borrow_mut();
    if shell.access.cli == Some(GitHubCliStatus::Checking) {
        shell.access.cli = status;
    }
    let unconfigured =
        !shell.access.oauth_configured && !shell.access.uses_cli() && shell.backend.auth.is_none();
    drop(shell);
    if unconfigured && selected {
        session(composition, Auth::Restore, cx);
    } else if unconfigured {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::NotConfigured),
            cx,
        );
    }
    cx.refresh_windows();
}

/// Read `gh` again and make its account the session. The current session ends only after `gh` supplies a token.
pub fn connect_github_cli(composition: &crate::Composition, cx: &mut App) {
    composition.borrow_mut().backend.reread_github_cli = false;
    connect(composition, cx);
}

fn connect(composition: &crate::Composition, cx: &mut App) {
    if composition.borrow().backend.auth.is_none() {
        composition.borrow_mut().access.cli = Some(GitHubCliStatus::Connecting);
        session(composition, Auth::GitHubCli, cx);
        cx.refresh_windows();
    }
}

pub fn reconnect(composition: &crate::Composition, cx: &mut App) {
    if composition.borrow().access.uses_cli() {
        connect_github_cli(composition, cx);
    } else {
        super::start(composition, cx);
    }
}

/// GitHub rejected the session. Read `gh` once more, and stop at a second rejection.
pub(super) fn reread_after_rejection(composition: &crate::Composition, cx: &mut App) -> bool {
    let mut shell = composition.borrow_mut();
    if !shell.access.uses_cli() || shell.backend.auth.is_some() {
        return false;
    }
    if std::mem::replace(&mut shell.backend.reread_github_cli, true) {
        shell.access.cli = Some(GitHubCliStatus::Failed(GitHubCliFailure::Rejected));
        return false;
    }
    drop(shell);
    dispatch(
        composition,
        Event::BackendChanged(BackendStatus::Starting),
        cx,
    );
    connect(composition, cx);
    true
}

pub(super) fn source(reply: &Value) -> CredentialSource {
    if reply.pointer("/ready/source").and_then(Value::as_str) == Some("gitHubCLI") {
        CredentialSource::GitHubCli
    } else {
        CredentialSource::OAuth
    }
}

/// Handle a failure that belongs to GitHub CLI. The selected source never changes here.
pub(super) fn finish_failure(
    composition: &crate::Composition,
    action: Auth,
    failure: Option<&Value>,
    cx: &mut App,
) -> bool {
    let typed = failure
        .and_then(|value| value.pointer("/gitHubCLI/_0"))
        .and_then(Value::as_str)
        .map(GitHubCliFailure::parse);
    let failure = match (typed, action) {
        (Some(failure), _) => failure,
        (None, Auth::GitHubCli) => GitHubCliFailure::Unverified,
        _ => return false,
    };
    let mut shell = composition.borrow_mut();
    shell.access.cli = Some(GitHubCliStatus::Failed(failure));
    if action == Auth::Restore {
        // Only a selected CLI fails this way during a restore.
        shell.access.source = CredentialSource::GitHubCli;
    }
    let selected = shell.access.uses_cli();
    if selected {
        shell.account = None;
    }
    let interrupted = matches!(
        shell.frontend.backend_status(),
        BackendStatus::Reconnecting(_)
    );
    drop(shell);
    if selected {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::SignedOut),
            cx,
        );
        super::diagnostics::stop_diagnostics(composition, cx);
        if failure == GitHubCliFailure::Unverified {
            retry_verification(composition, cx);
        }
    } else if interrupted {
        session(composition, Auth::Restore, cx);
    }
    cx.refresh_windows();
    true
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
                    && shell.access.uses_cli()
                    && shell.access.cli
                        == Some(GitHubCliStatus::Failed(GitHubCliFailure::Unverified))
            };
            if waiting {
                session(&composition, Auth::Restore, cx);
            }
        });
    })
    .detach();
}
