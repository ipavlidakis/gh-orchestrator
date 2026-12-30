use gh_backend::{
    Message, Scope, ScopeId,
    support::ViewedEvent,
    viewer::{WriteFailure, write_failure},
};
use gpui::App;
use platform_composition_core::dashboard::{Authority, BackendFailure, PullRequestAddress};
use pull_request_feature_ui::host::NativeHost;
use serde_json::{Value, json};
use uuid::Uuid;

/// Each viewer keeps its own
/// scope and completion tickets, independent of dashboard request bookkeeping.
#[derive(Clone, Copy)]
pub struct ViewerScope(ScopeId);

pub fn open_viewer(
    composition: &crate::Composition,
    address: &PullRequestAddress,
    _cx: &App,
) -> Option<ViewerScope> {
    composition
        .borrow()
        .backend
        .open(Scope::PullRequest(address.clone()))
        .map(ViewerScope)
}

pub fn close_viewer(composition: &crate::Composition, scope: ViewerScope, _cx: &App) {
    composition.borrow().backend.close(scope.0);
}

pub fn read_viewer(
    composition: &crate::Composition,
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    expected: &'static str,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
        composition,
        scope,
        authority,
        command,
        move |reply| {
            reply
                .pointer("/read/_0/viewer/_0")?
                .get(expected)?
                .get("_0")
        },
        completion,
        cx,
    )
}

pub fn read_viewer_actions(
    composition: &crate::Composition,
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
        composition,
        scope,
        authority,
        command,
        |reply| reply.pointer("/read/_0/actionsFeature/_0/details"),
        completion,
        cx,
    )
}

fn read_viewer_payload(
    composition: &crate::Composition,
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    extract: impl Fn(&Value) -> Option<&Value> + 'static,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    _cx: &mut App,
) -> bool {
    composition
        .borrow_mut()
        .backend
        .submit(
            scope.0,
            Some(authority),
            command,
            move |_, _, message, cx| {
                let reply = match message {
                    Message::Success(success)
                        if success.authority == Some(Uuid::from_bytes(authority.0)) =>
                    {
                        extract(&success.reply)
                            .cloned()
                            .ok_or(BackendFailure::Unavailable)
                    }
                    Message::Success(_) => Err(BackendFailure::StaleReference),
                    Message::Failure(error) => Err(error),
                };
                completion(reply, cx);
            },
        )
        .is_some()
}
/// The command of one change of a viewer.
pub(crate) fn write_command(address: Value, tag: &str, fields: Value, command: Uuid) -> Value {
    json!({"write":{"_0":{"viewer":{"_0":{
        "address":address, "operation":{tag:fields}
    }}},"command":command}})
}
/// Submits one signed v2 mutation on the same viewer binding that issued its targets.
#[allow(clippy::too_many_arguments)]
pub fn write_viewer(
    composition: &crate::Composition,
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    id: Uuid,
    expected: &'static str,
    completion: impl Fn(Result<Value, WriteFailure>, Option<ViewedEvent>, &mut App) + 'static,
    host: NativeHost,
) -> bool {
    // The views offer no write that the host has no control for. This refuses one anyway.
    let allowed = command
        .pointer("/write/_0/viewer/_0/operation")
        .and_then(Value::as_object)
        .and_then(|operation| operation.keys().next())
        .is_some_and(|operation| host.writes.allows(operation));
    if !allowed {
        return false;
    }
    composition
        .borrow_mut()
        .backend
        .submit_with_failure(
            scope.0,
            Some(authority),
            command,
            move |_, _, message, failure, cx| {
                let event = failure
                    .as_ref()
                    .and_then(|failure| ViewedEvent::from_write_failure(failure, id));
                let result = match message {
                    Message::Success(success)
                        if success.authority == Some(Uuid::from_bytes(authority.0)) =>
                    {
                        success
                            .reply
                            .pointer("/written/_0/viewer/_0")
                            .and_then(|viewer| viewer.get(expected))
                            .and_then(|payload| {
                                if expected == "acknowledged"
                                    && payload.as_object().is_some_and(|object| object.is_empty())
                                {
                                    Some(Value::Null)
                                } else {
                                    payload.get("_0").cloned()
                                }
                            })
                            .ok_or(WriteFailure::Uncertain)
                    }
                    Message::Success(_) => Err(WriteFailure::Uncertain),
                    Message::Failure(_) => Err(write_failure(failure.as_ref(), id)),
                };
                completion(result, event, cx);
            },
        )
        .is_some()
}

#[cfg(test)]
mod tests;
