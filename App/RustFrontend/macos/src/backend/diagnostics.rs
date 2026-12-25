use crate::Shell;
use gh_backend::{Message, Scope, ScopeId};
use gh_rust_frontend::{dashboard::Authority, frontend::BackendStatus};
use gpui::App;
use serde_json::json;

pub(super) fn watch_diagnostics(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let BackendStatus::Ready(authority) = *shell.frontend.backend_status() else {
        return;
    };
    if shell.backend.diagnostics.is_some() {
        return;
    }
    if let Some(scope) = shell.backend.open(Scope::Diagnostics) {
        shell.backend.diagnostics = Some(scope);
        sync_diagnostics(scope, authority, false, cx);
    }
}

fn sync_diagnostics(scope: ScopeId, authority: Authority, wait: bool, cx: &mut App) {
    let accepted = cx.global_mut::<Shell>().backend.submit(
        scope,
        Some(authority),
        json!({ "synchronize": { "wait": wait } }),
        move |_, reply, cx| {
            let shell = cx.global_mut::<Shell>();
            if shell.backend.diagnostics != Some(scope) {
                return;
            }
            match reply {
                Message::Success(reply) => {
                    if let Some(records) = reply.reply.pointer("/feed/_0/snapshot/diagnostics/_0")
                        && let Ok(records) = serde_json::from_value(records.clone())
                    {
                        shell.diagnostics = records;
                        cx.refresh_windows();
                    }
                    sync_diagnostics(scope, authority, true, cx);
                }
                Message::Failure(_) => stop_diagnostics(cx),
                Message::Prompt(_) => {}
            }
        },
    );
    if accepted.is_none() {
        stop_diagnostics(cx);
    }
}

pub(super) fn stop_diagnostics(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    if let Some(scope) = shell.backend.diagnostics.take() {
        shell.backend.close(scope);
    }
    shell.diagnostics.clear();
}
