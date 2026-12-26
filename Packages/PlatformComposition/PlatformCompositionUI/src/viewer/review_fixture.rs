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
        "resume" => review_flow::resume(id, cx),
        _ => {
            if let Ok(value) = serde_json::from_str::<Value>(action) {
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

pub(super) fn send(id: u64, attempt: Attempt, request: Value, cx: &mut App) {
    fixture::record("review-write", &request.to_string());
    let (tag, fields, _) = attempt.operation();
    let result = FIXTURE.with_borrow_mut(|fixture| {
        let mode = std::mem::take(&mut fixture.next);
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
            _ => json!({"id":format!("fixture-{}",attempt.id),"body":fields["body"],"createdAt":819_999_000.0,
                "url":"https://github.com/octo-labs/workbench/pull/42#discussion_r101"}),
        };
        match mode.as_str() {
            "denied" => Err(WriteFailure::Rejected { message: "GitHub denied this change.".into(), stale_diff: false }),
            "stale" => Err(WriteFailure::Rejected { message: "The base or head commit changed on GitHub.".into(), stale_diff: true }),
            "lost-http" | "lost-xpc" | "unconfirmed" => {
                fixture.receipts.insert((id, attempt.id), (receipt, mode != "unconfirmed"));
                Err(WriteFailure::Uncertain)
            }
            _ => Ok(receipt),
        }
    });
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(150))
            .await;
        cx.update(|cx| review_flow::finish_write(id, attempt, result, cx));
    })
    .detach();
}

pub(super) fn read(
    id: u64,
    attempt: Attempt,
    request: Value,
    completion: impl FnOnce(Option<Value>, &mut App) + 'static,
    cx: &mut App,
) {
    fixture::record("review-read", &request.to_string());
    let response = FIXTURE.with_borrow(|fixture| {
        let (receipt, recorded) = fixture.receipts.get(&(id, attempt.id))?;
        if !recorded {
            return None;
        }
        if let Action::Resolve { .. } = attempt.action {
            let mut thread = receipt.clone();
            thread["path"] = json!("Sources/Branches.swift");
            thread["isOutdated"] = json!(false);
            let paging = json!({"hasNextPage":false});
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
