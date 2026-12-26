use super::{
    Transport, Windows, handle,
    state::{ViewedAttempt, ViewedRequest},
    wire,
};
use crate::backend;
use gh_backend::viewer::WriteFailure;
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
        return;
    };
    match request {
        ViewedRequest::Write(attempt) => write(composition, id, attempt, cx),
        ViewedRequest::Check(attempt) => check(composition, id, attempt, cx),
    }
}

fn write(composition: &crate::Composition, id: u64, attempt: ViewedAttempt, cx: &mut App) {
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
                    move |result, cx| {
                        if let Some(composition) = composition_ref.upgrade() {
                            finish_write(&composition, id, pending.clone(), result, cx);
                        }
                    },
                )
            });
            if !accepted {
                finish_write(
                    composition,
                    id,
                    attempt,
                    Err(WriteFailure::Rejected {
                        message: "The request could not start. Try again when GitHub is connected."
                            .into(),
                        stale_diff: false,
                    }),
                    cx,
                );
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => {
            super::review_fixture::send_viewed(composition, id, attempt, request, cx)
        }
    }
}

pub(super) fn finish_write(
    composition: &crate::Composition,
    id: u64,
    attempt: ViewedAttempt,
    result: Result<Value, WriteFailure>,
    cx: &mut App,
) {
    match result {
        Ok(_) => finish_check(id, &attempt, Some(attempt.desired), cx),
        Err(WriteFailure::Rejected {
            message,
            stale_diff,
        }) => super::update(id, cx, |view| {
            view.state.reject_file_viewed(&attempt, message, stale_diff);
        }),
        Err(WriteFailure::Uncertain | WriteFailure::InvalidReceipt) => {
            check(composition, id, attempt, cx)
        }
    }
}

fn check(composition: &crate::Composition, id: u64, attempt: ViewedAttempt, cx: &mut App) {
    let Some(view) = handle(id, cx).and_then(|window| window.read(cx).ok()) else {
        return;
    };
    let mut fields = json!({"path": attempt.path, "expected": attempt.revision});
    if let Some(after) = &attempt.after {
        fields["after"] = json!(after);
    }
    let request = wire::request(&view.state.link.address, "fileViewed", fields);
    let windows = cx.global::<Windows>();
    let Some(entry) = windows.entries.values().find(|entry| entry.id == id) else {
        return;
    };
    match entry.transport {
        Transport::Scoped(scope) => {
            let pending = attempt.clone();
            let accepted = windows.authority.is_some_and(|authority| {
                backend::read_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    "fileViewed",
                    move |result, cx| {
                        finish_check(
                            id,
                            &pending,
                            result.ok().and_then(|value| value.as_bool()),
                            cx,
                        )
                    },
                    cx,
                )
            });
            if !accepted {
                finish_check(id, &attempt, None, cx);
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => super::review_fixture::read_viewed(id, attempt, request, cx),
    }
}

pub(super) fn finish_check(id: u64, attempt: &ViewedAttempt, status: Option<bool>, cx: &mut App) {
    super::update(id, cx, |view| {
        view.state.finish_file_viewed(attempt, status)
    });
}
