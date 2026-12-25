use crate::Shell;
use gh_backend::{
    Message, Scope, ScopeId,
    viewer::{WriteFailure, write_failure},
};
use gh_rust_frontend::dashboard::{Authority, BackendFailure, PullRequestAddress};
use gpui::App;
use serde_json::Value;
use uuid::Uuid;

/// Each viewer keeps its own
/// scope and completion tickets, independent of dashboard request bookkeeping.
#[derive(Clone, Copy)]
pub struct ViewerScope(ScopeId);

pub fn open_viewer(address: &PullRequestAddress, cx: &App) -> Option<ViewerScope> {
    cx.global::<Shell>()
        .backend
        .open(Scope::PullRequest(address.clone()))
        .map(ViewerScope)
}

pub fn close_viewer(scope: ViewerScope, cx: &App) {
    cx.global::<Shell>().backend.close(scope.0);
}

pub fn read_viewer(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    expected: &'static str,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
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
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
        scope,
        authority,
        command,
        |reply| reply.pointer("/read/_0/actionsFeature/_0/details"),
        completion,
        cx,
    )
}

fn read_viewer_payload(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    extract: impl Fn(&Value) -> Option<&Value> + 'static,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    cx.global_mut::<Shell>()
        .backend
        .submit(scope.0, Some(authority), command, move |_, message, cx| {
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
                Message::Prompt(_) => return,
            };
            completion(reply, cx);
        })
        .is_some()
}
/// Submits one signed v2 mutation on the same viewer binding that issued its targets.
pub fn write_viewer(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    id: Uuid,
    expected: &'static str,
    completion: impl Fn(Result<Value, WriteFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    cx.global_mut::<Shell>()
        .backend
        .submit_with_failure(
            scope.0,
            Some(authority),
            command,
            move |_, message, failure, cx| {
                let result = match message {
                    Message::Success(success)
                        if success.authority == Some(Uuid::from_bytes(authority.0)) =>
                    {
                        success
                            .reply
                            .pointer("/written/_0/viewer/_0")
                            .and_then(|viewer| viewer.get(expected))
                            .and_then(|payload| payload.get("_0"))
                            .cloned()
                            .ok_or(WriteFailure::Uncertain)
                    }
                    Message::Success(_) => Err(WriteFailure::Uncertain),
                    Message::Failure(_) => Err(write_failure(failure.as_ref(), id)),
                    Message::Prompt(_) => return,
                };
                completion(result, cx);
            },
        )
        .is_some()
}
