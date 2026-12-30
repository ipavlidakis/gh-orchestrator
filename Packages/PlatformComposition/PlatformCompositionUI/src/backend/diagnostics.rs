use gh_backend::{Message, Scope, ScopeId};
use gpui::App;
use platform_composition_core::{dashboard::Authority, frontend::BackendStatus};
use serde_json::json;

pub(super) fn watch_diagnostics(composition: &crate::Composition, cx: &mut App) {
    let mut shell = composition.borrow_mut();
    let BackendStatus::Ready(authority) = *shell.frontend.backend_status() else {
        return;
    };
    if shell.backend.diagnostics.is_some() {
        return;
    }
    if let Some(scope) = shell.backend.open(Scope::Diagnostics) {
        shell.backend.diagnostics = Some(scope);
        drop(shell);
        sync_diagnostics(composition, scope, authority, false, cx);
    }
}

fn sync_diagnostics(
    composition: &crate::Composition,
    scope: ScopeId,
    authority: Authority,
    wait: bool,
    cx: &mut App,
) {
    let accepted = composition.borrow_mut().backend.submit(
        scope,
        Some(authority),
        json!({ "synchronize": { "wait": wait } }),
        move |composition, _, reply, cx| {
            let mut shell = composition.borrow_mut();
            if shell.backend.diagnostics != Some(scope) {
                return;
            }
            match reply {
                Message::Success(reply) => {
                    if let Some(records) = reply.reply.pointer("/feed/_0/snapshot/diagnostics/_0")
                        && let Ok(records) = serde_json::from_value(records.clone())
                    {
                        shell.diagnostics = records;
                        // The Settings check of the fixture app reads this line.
                        if cfg!(debug_assertions) && std::env::var_os("GHO_FIXTURE_PORT").is_some()
                        {
                            eprintln!("diagnostics: {} requests", shell.diagnostics.len());
                        }
                        cx.refresh_windows();
                    }
                    drop(shell);
                    sync_diagnostics(composition, scope, authority, true, cx);
                }
                Message::Failure(_) => {
                    drop(shell);
                    stop_diagnostics(composition, cx);
                }
            }
        },
    );
    if accepted.is_none() {
        stop_diagnostics(composition, cx);
    }
}

pub(super) fn stop_diagnostics(composition: &crate::Composition, _cx: &mut App) {
    let mut shell = composition.borrow_mut();
    if let Some(scope) = shell.backend.diagnostics.take() {
        shell.backend.close(scope);
    }
    shell.diagnostics.clear();
}
