//! Offline native frontend receipt fixture. Every wire request is recorded.

use super::{Windows, fixture, review::*, review_flow};
use gpui::App;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap, time::Duration};
use uuid::Uuid;

type Receipt = (Value, bool);

#[derive(Default)]
struct Fixture {
    next: String,
    receipts: HashMap<(u64, Uuid), Receipt>,
}

thread_local! {
    static FIXTURE: RefCell<Fixture> = RefCell::new(Fixture::default());
}

pub(super) fn command(composition: &crate::Composition, line: &str, cx: &mut App) -> bool {
    if let Some(mode) = line.strip_prefix("viewer-review-result ") {
        FIXTURE.with_borrow_mut(|fixture| fixture.next = mode.to_owned());
        return true;
    }
    let Some(action) = line.strip_prefix("viewer-review ") else {
        return false;
    };
    let Some(id) = cx
        .global::<Windows>()
        .entries
        .values()
        .map(|entry| entry.id)
        .max()
    else {
        return true;
    };
    match action {
        "open" => review_flow::open_review(id, cx),
        "resume" => review_flow::resume(composition, id, cx),
        _ => {
            if let Some(change) = action.strip_prefix("lifecycle ").and_then(|name| {
                LifecycleChange::ALL
                    .into_iter()
                    .find(|change| json!(change) == name)
            }) {
                review_flow::change_lifecycle(composition, id, change, cx);
            } else if let Ok(value) = serde_json::from_str::<Value>(action) {
                if value["document"].as_bool() == Some(true) {
                    review_flow::document_action(
                        composition,
                        id,
                        value["kind"].as_str().unwrap_or_default(),
                        &value,
                        cx,
                    );
                } else if let Some(generation) = super::handle(id, cx)
                    .and_then(|window| window.read(cx).ok())
                    .map(|view| view.state.writes.composer_epoch)
                {
                    review_flow::sheet_action(composition, id, generation, &value, cx);
                }
            }
        }
    }
    true
}

/// `slow` keeps one write in flight long enough to capture its progress.
fn delay(mode: &str) -> Duration {
    Duration::from_millis(if mode == "slow" { 6_000 } else { 150 })
}

pub(super) fn send(
    composition: &crate::Composition,
    id: u64,
    attempt: Attempt,
    request: Value,
    cx: &mut App,
) {
    fixture::record("review-write", &request.to_string());
    let (tag, fields, _) = attempt.operation();
    let mode = FIXTURE.with_borrow_mut(|fixture| std::mem::take(&mut fixture.next));
    let delay = delay(&mode);
    let result = FIXTURE.with_borrow_mut(|fixture| {
        let receipt = match tag {
            "submitReview" => {
                let state = match fields["_0"]["event"].as_str() {
                    Some("APPROVE") => "APPROVED",
                    Some("REQUEST_CHANGES") => "CHANGES_REQUESTED",
                    _ => "COMMENTED",
                };
                json!({"id":"fixture-review-receipt","kind":"PullRequestReview", "body":fields["_0"]["body"],
                    "state":state,"createdAt":819_999_000.0,"url":"https://github.com/octo-labs/workbench/pull/42#pullrequestreview-101"})
            }
            "setResolved" => json!({"id":fields["threadID"],"isResolved":fields["resolved"],
                "viewerCanResolve":true,"viewerCanUnresolve":true}),
            "deleteComment" => Value::Null,
            "updateLifecycle" => {
                let mut status = fields["expected"].clone();
                match fields["action"].as_str().unwrap_or_default() {
                    "readyForReview" => status["isDraft"] = false.into(),
                    "convertToDraft" => status["isDraft"] = true.into(),
                    "close" => status["state"] = "CLOSED".into(),
                    "reopen" => status["state"] = "OPEN".into(),
                    "archive" => {
                        status["state"] = "CLOSED".into();
                        status["isArchived"] = true.into();
                    }
                    "unarchive" => status["isArchived"] = false.into(),
                    "lock" => status["locked"] = true.into(),
                    _ => status["locked"] = false.into(),
                }
                status
            }
            "merge" => super::merge_fixture::receipt(&fields),
            "setDescriptionTask" | "updateComment" => super::review_data::edited(&fields),
            _ if super::metadata_fixture::receipt(tag, &fields).is_some() => {
                super::metadata_fixture::receipt(tag, &fields).unwrap_or_default()
            }
            _ => json!({"id":format!("fixture-{}",attempt.id),"body":fields["body"],"createdAt":819_999_000.0,
                "url":"https://github.com/octo-labs/workbench/pull/42#discussion_r101"}),
        };
        match mode.as_str() {
            "denied" => Err(WriteFailure::Rejected { message: "GitHub denied this change.".into(), stale_diff: false }),
            "refused" => {
                let refusal = json!({"backend":{"_0":{"viewer":{"_0":{"actionRejected":{"_0":{"refusedMerge":{}}}}}}}});
                Err(gh_backend::viewer::write_failure(Some(&refusal), attempt.id))
            }
            "stale" => Err(WriteFailure::Rejected { message: "The base or head commit changed on GitHub.".into(), stale_diff: true }),
            "lost-http" | "lost-xpc" | "unconfirmed" => {
                fixture.receipts.insert((id, attempt.id), (receipt, mode != "unconfirmed"));
                Err(WriteFailure::Uncertain)
            }
            _ => {
                super::review_data::keep(&receipt);
                super::merge_fixture::keep(tag, &receipt);
                Ok(receipt)
            }
        }
    });
    let composition = std::rc::Rc::downgrade(composition);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            if let Some(composition) = composition.upgrade() {
                review_flow::finish_write(&composition, id, attempt, result, cx);
            }
        });
    })
    .detach();
}

pub(super) fn read(
    id: u64,
    attempt: Attempt,
    operation: &str,
    request: Value,
    completion: impl FnOnce(Option<Value>, &mut App) + 'static,
    cx: &mut App,
) {
    fixture::record("review-read", &request.to_string());
    let response = FIXTURE.with_borrow(|fixture| {
        let (receipt, recorded) = fixture.receipts.get(&(id, attempt.id))?;
        let paging = json!({"hasNextPage":false});
        if let Action::Delete(deletion) = &attempt.action {
            let listed = match (operation, &deletion.thread) {
                ("threads", Some(thread)) => vec![json!({"id":thread})],
                _ if *recorded => vec![],
                _ => vec![json!({"id":deletion.comment})],
            };
            return Some(json!({"nodes":listed,"pageInfo":paging}));
        }
        if !recorded {
            return None;
        }
        if let Action::Resolve { .. } = attempt.action {
            let mut thread = receipt.clone();
            thread["path"] = json!("Sources/Branches.swift");
            thread["isOutdated"] = json!(false);
            thread["comments"] = json!({"nodes":[],"pageInfo":paging});
            Some(json!({"nodes":[thread],"pageInfo":paging}))
        } else {
            Some(receipt.clone())
        }
    });
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        cx.update(|cx| completion(response, cx));
    })
    .detach();
}

pub(super) fn send_viewed(
    composition: &crate::Composition,
    id: u64,
    attempt: super::state::ViewedAttempt,
    action: gh_backend::support::ViewedAction,
    request: Value,
    cx: &mut App,
) {
    fixture::record("review-write", &request.to_string());
    let mut delay = delay("");
    let result = FIXTURE.with_borrow_mut(|fixture| match fixture.next.as_str() {
        "slow" => {
            delay = self::delay(&std::mem::take(&mut fixture.next));
            Ok(Value::Null)
        }
        "denied" => {
            fixture.next.clear();
            Err(WriteFailure::Rejected {
                message: "GitHub denied this change.".into(),
                stale_diff: false,
            })
        }
        "lost-http" | "lost-xpc" | "unconfirmed" => Err(WriteFailure::Uncertain),
        _ => Ok(Value::Null),
    });
    let composition = std::rc::Rc::downgrade(composition);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            if let Some(composition) = composition.upgrade() {
                super::viewed::finish_write(&composition, id, attempt, action, result, None, cx);
            }
        });
    })
    .detach();
}

pub(super) fn read_viewed(
    id: u64,
    attempt: super::state::ViewedAttempt,
    request: Value,
    cx: &mut App,
) {
    fixture::record("review-read", &request.to_string());
    let status = FIXTURE.with_borrow_mut(|fixture| {
        (std::mem::take(&mut fixture.next) != "unconfirmed").then_some(attempt.desired)
    });
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        cx.update(|cx| super::viewed::finish_check(id, &attempt, status, cx));
    })
    .detach();
}
