use super::{
    Transport, Windows, handle,
    state::{ViewedAttempt, ViewedRequest},
    wire,
};
use crate::backend;
use gh_backend::{
    support::{Cause, ViewedAction, ViewedEvent},
    viewer::WriteFailure,
};
use gpui::App;
use serde_json::{Value, json};

pub(super) fn toggle(composition: &crate::Composition, id: u64, path: &str, cx: &mut App) {
    let Some(request) = handle(id, cx).and_then(|window| {
        window
            .update(cx, |viewer, _, cx| {
                let request = viewer.state.begin_file_viewed(path);
                cx.notify();
                request
            })
            .ok()
            .flatten()
    }) else {
        composition
            .borrow_mut()
            .app_timeline
            .begin(ViewedEvent::Ignored);
        return;
    };
    match request {
        ViewedRequest::Write(attempt) => {
            let action = composition
                .borrow_mut()
                .app_timeline
                .begin(ViewedEvent::Admitted);
            write(composition, id, attempt, action, cx);
        }
        ViewedRequest::Check(attempt) => {
            let action = composition
                .borrow_mut()
                .app_timeline
                .begin(ViewedEvent::RetryingCheck);
            check(composition, id, attempt, action, cx);
        }
    }
}

fn write(
    composition: &crate::Composition,
    id: u64,
    attempt: ViewedAttempt,
    action: ViewedAction,
    cx: &mut App,
) {
    let windows = cx.global::<Windows>();
    let Some(entry) = windows.entries.values().find(|entry| entry.id == id) else {
        return;
    };
    let Some(view) = handle(id, cx).and_then(|window| window.read(cx).ok()) else {
        return;
    };
    let request = json!({"write":{"_0":{"viewer":{"_0":{
        "address": wire::address(&view.state.link.address),
        "operation": {"setFileViewed": {
            "path": attempt.path, "viewed": attempt.desired, "expected": attempt.revision
        }}
    }}},"command":attempt.id}});
    match entry.transport {
        Transport::Scoped(scope) => {
            let pending = attempt.clone();
            let composition_ref = std::rc::Rc::downgrade(composition);
            let accepted = windows.authority.is_some_and(|authority| {
                backend::write_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    attempt.id,
                    "acknowledged",
                    move |result, event, cx| {
                        if let Some(composition) = composition_ref.upgrade() {
                            finish_write(
                                &composition,
                                id,
                                pending.clone(),
                                action,
                                result,
                                event,
                                cx,
                            );
                        }
                    },
                )
            });
            if accepted {
                record(composition, action, ViewedEvent::HelperAccepted);
            } else {
                finish_write(
                    composition,
                    id,
                    attempt,
                    action,
                    Err(WriteFailure::Rejected {
                        message: "The request could not start. Try again when GitHub is connected."
                            .into(),
                        stale_diff: false,
                    }),
                    Some(ViewedEvent::HelperUnavailable),
                    cx,
                );
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => {
            super::review_fixture::send_viewed(composition, id, attempt, action, request, cx)
        }
    }
}

pub(super) fn finish_write(
    composition: &crate::Composition,
    id: u64,
    attempt: ViewedAttempt,
    action: ViewedAction,
    result: Result<Value, WriteFailure>,
    event: Option<ViewedEvent>,
    cx: &mut App,
) {
    let event = event.unwrap_or(match &result {
        Ok(_) => ViewedEvent::Acknowledged,
        Err(WriteFailure::Rejected {
            stale_diff: true, ..
        }) => ViewedEvent::PreflightStale,
        Err(WriteFailure::Rejected { .. }) => ViewedEvent::Rejected(None, Cause::BackendFailure),
        Err(WriteFailure::Uncertain) => ViewedEvent::Unconfirmed(None),
        Err(WriteFailure::InvalidReceipt) => ViewedEvent::ReceiptMismatch,
    });
    // Neither message fits a session that uses the GitHub CLI's own token.
    let uses_cli = composition.borrow().access.uses_cli();
    let needs_approval = !uses_cli && event.needs_oauth_approval();
    let cli_message = uses_cli.then(|| event.github_cli_message()).flatten();
    record(composition, action, event);
    match result {
        Err(WriteFailure::Rejected { .. }) if needs_approval => super::update(id, cx, |view| {
            view.state.require_viewed_approval(&attempt);
        }),
        Ok(_) => finish_check(id, &attempt, Some(attempt.desired), cx),
        Err(WriteFailure::Rejected {
            message,
            stale_diff,
        }) => super::update(id, cx, |view| {
            let message = cli_message.map_or(message, str::to_owned);
            view.state.reject_file_viewed(&attempt, message, stale_diff);
        }),
        Err(WriteFailure::Uncertain | WriteFailure::InvalidReceipt) => {
            record(composition, action, ViewedEvent::Checking);
            check(composition, id, attempt, action, cx)
        }
    }
}

fn check(
    composition: &crate::Composition,
    id: u64,
    attempt: ViewedAttempt,
    action: ViewedAction,
    cx: &mut App,
) {
    let Some(view) = handle(id, cx).and_then(|window| window.read(cx).ok()) else {
        record(composition, action, ViewedEvent::CheckUnavailable);
        return;
    };
    let mut fields = json!({"path": attempt.path, "expected": attempt.revision});
    if let Some(after) = &attempt.after {
        fields["after"] = json!(after);
    }
    let request = wire::request(&view.state.link.address, "fileViewed", fields);
    let windows = cx.global::<Windows>();
    let Some(entry) = windows.entries.values().find(|entry| entry.id == id) else {
        record(composition, action, ViewedEvent::CheckUnavailable);
        return;
    };
    match entry.transport {
        Transport::Scoped(scope) => {
            let pending = attempt.clone();
            let composition_ref = std::rc::Rc::downgrade(composition);
            let accepted = windows.authority.is_some_and(|authority| {
                backend::read_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    "fileViewed",
                    move |result, cx| {
                        let status = result.as_ref().ok().and_then(Value::as_bool);
                        if let Some(composition) = composition_ref.upgrade() {
                            let event = match status {
                                Some(viewed) if viewed == pending.desired => {
                                    ViewedEvent::CheckMatched
                                }
                                Some(_) => ViewedEvent::CheckUnchanged,
                                None => match result {
                                    Err(failure) => ViewedEvent::from_check_failure(&failure),
                                    Ok(_) => ViewedEvent::CheckFailed(Cause::InvalidResponse),
                                },
                            };
                            record(&composition, action, event);
                        }
                        finish_check(id, &pending, status, cx)
                    },
                    cx,
                )
            });
            if !accepted {
                record(composition, action, ViewedEvent::CheckUnavailable);
                finish_check(id, &attempt, None, cx);
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => super::review_fixture::read_viewed(id, attempt, request, cx),
    }
}

fn record(composition: &crate::Composition, action: ViewedAction, event: ViewedEvent) {
    composition.borrow_mut().app_timeline.record(action, event);
}

pub(super) fn finish_check(id: u64, attempt: &ViewedAttempt, status: Option<bool>, cx: &mut App) {
    super::update(id, cx, |view| {
        view.state.finish_file_viewed(attempt, status)
    });
}
