//! Reads that settle a write whose response was lost. Nothing is sent twice.
use super::{Transport, Windows, handle, review::*, review_flow, state::Resource, wire};
use crate::backend;
use gpui::App;
use platform_composition_core::viewer::Paging;
use serde_json::{Value, json};
use std::rc::Rc;

const PAGE_LIMIT: usize = 80;

enum Finding {
    Confirmed(Box<Confirmed>),
    Unchanged,
    Unknown,
}

enum Step {
    NextPage,
    Done(Finding),
    /// The thread remains. Look for the comment among all of its replies.
    ReadReplies(String),
}

type Inspect = Rc<dyn Fn(&[Value]) -> Step>;

/// Pages through one collection until `inspect` settles it or the pages end.
#[derive(Clone)]
struct Search {
    operation: &'static str,
    fields: Value,
    inspect: Inspect,
    at_end: fn() -> Finding,
}

pub(super) fn confirm(composition: &crate::Composition, id: u64, cx: &mut App) {
    let Some(attempt) = handle(id, cx).and_then(|window| {
        window
            .update(cx, |view, _, cx| {
                let attempt = view.state.writes.check();
                cx.notify();
                attempt
            })
            .ok()
            .flatten()
    }) else {
        return;
    };
    let loading = |resources: &[Resource], cx: &App| {
        handle(id, cx)
            .and_then(|window| window.read(cx).ok())
            .is_none_or(|view| resources.iter().any(|read| view.state.loading(read)))
    };
    if let Some(request) = attempt.confirmation() {
        // This read would replace the window's own read of the same values.
        let shared = match request.0 {
            "summary" => Some(Resource::Summary),
            "reviewRequests" => Some(Resource::ReviewRequests),
            "projectItems" => Some(Resource::ProjectItems),
            _ => None,
        };
        if shared.is_some_and(|resource| loading(&[resource], cx)) {
            finish(composition, id, &attempt, Finding::Unknown, cx);
            return;
        }
        let pending = attempt.clone();
        let completed = Rc::downgrade(composition);
        read(
            composition,
            id,
            request,
            attempt,
            move |value, cx| {
                let finding = value.map_or(Finding::Unknown, |value| {
                    if pending.left_unchanged(&value) {
                        Finding::Unchanged
                    } else {
                        pending.observed(value).map_or(Finding::Unknown, |outcome| {
                            Finding::Confirmed(Box::new(outcome))
                        })
                    }
                });
                if let Some(composition) = completed.upgrade() {
                    finish(&composition, id, &pending, finding, cx);
                }
            },
            cx,
        );
        return;
    }
    let search = match &attempt.action {
        Action::Resolve { thread, resolved } => find_resolution(thread.clone(), *resolved),
        Action::Delete(deletion) => find_deleted(deletion),
        _ => return,
    };
    // A read that started before the write could not confirm it.
    let mut resources = vec![Resource::Threads, Resource::FileThreads];
    if let Action::Delete(deletion) = &attempt.action {
        resources.push(Resource::Activity);
        if let Some(thread) = &deletion.thread {
            resources.push(Resource::Replies(thread.clone()));
            resources.push(Resource::FileReplies(thread.clone()));
        }
    }
    if loading(&resources, cx) {
        finish(composition, id, &attempt, Finding::Unknown, cx);
        return;
    }
    run(composition, id, attempt, search, Paging::default(), cx);
}

fn find_resolution(thread: String, resolved: bool) -> Search {
    Search {
        operation: "threads",
        fields: json!({}),
        inspect: Rc::new(move |nodes| {
            let Some(found) = find(nodes, &thread) else {
                return Step::NextPage;
            };
            Step::Done(
                serde_json::from_value::<wire::Thread>(found.clone())
                    .ok()
                    .filter(|found| found.is_resolved == resolved)
                    .map_or(Finding::Unknown, |found| {
                        Finding::Confirmed(Box::new(Confirmed::Resolution(
                            Resolution::from_thread(&found),
                        )))
                    }),
            )
        }),
        at_end: || Finding::Unknown,
    }
}

fn find_deleted(deletion: &Deletion) -> Search {
    let comment = deletion.comment.clone();
    let deleted = || Finding::Confirmed(Box::new(Confirmed::Deleted));
    match deletion.thread.clone() {
        None => Search {
            operation: "activity",
            fields: json!({}),
            inspect: Rc::new(move |nodes| still_listed(nodes, &comment)),
            at_end: deleted,
        },
        // GitHub removes a thread with its last comment.
        Some(thread) => Search {
            operation: "threads",
            fields: json!({}),
            inspect: Rc::new(move |nodes| match find(nodes, &thread) {
                Some(_) => Step::ReadReplies(thread.clone()),
                None => Step::NextPage,
            }),
            at_end: deleted,
        },
    }
}

fn find<'a>(nodes: &'a [Value], id: &str) -> Option<&'a Value> {
    nodes.iter().find(|node| node["id"] == id)
}

fn still_listed(nodes: &[Value], comment: &str) -> Step {
    if find(nodes, comment).is_some() {
        Step::Done(Finding::Unchanged)
    } else {
        Step::NextPage
    }
}

fn run(
    composition: &crate::Composition,
    id: u64,
    attempt: Attempt,
    search: Search,
    mut paging: Paging,
    cx: &mut App,
) {
    let cursor = paging.next.clone();
    let mut fields = search.fields.clone();
    if let Some(after) = &cursor {
        fields["after"] = json!(after);
    }
    let pending = attempt.clone();
    let completed = Rc::downgrade(composition);
    read(
        composition,
        id,
        (search.operation, fields, search.operation),
        attempt,
        move |value, cx| {
            let Some(composition) = completed.upgrade() else {
                return;
            };
            let Some(page) =
                value.and_then(|value| serde_json::from_value::<wire::Page<Value>>(value).ok())
            else {
                finish(&composition, id, &pending, Finding::Unknown, cx);
                return;
            };
            match (search.inspect)(&page.nodes) {
                Step::Done(finding) => finish(&composition, id, &pending, finding, cx),
                Step::ReadReplies(thread) => {
                    let Action::Delete(deletion) = &pending.action else {
                        return;
                    };
                    let comment = deletion.comment.clone();
                    let replies = Search {
                        operation: "replies",
                        fields: json!({"threadID":thread}),
                        inspect: Rc::new(move |nodes| still_listed(nodes, &comment)),
                        at_end: search.at_end,
                    };
                    run(&composition, id, pending, replies, Paging::default(), cx);
                }
                Step::NextPage => {
                    let info = page.page_info;
                    if !paging.accept(
                        cursor.is_none(),
                        info.has_next_page,
                        info.end_cursor,
                        PAGE_LIMIT,
                    ) {
                        finish(&composition, id, &pending, Finding::Unknown, cx);
                    } else if paging.next.is_some() {
                        run(&composition, id, pending, search, paging, cx);
                    } else {
                        finish(&composition, id, &pending, (search.at_end)(), cx);
                    }
                }
            }
        },
        cx,
    );
}

fn read(
    composition: &crate::Composition,
    id: u64,
    (tag, fields, expected): (&'static str, Value, &'static str),
    attempt: Attempt,
    completion: impl FnOnce(Option<Value>, &mut App) + 'static,
    cx: &mut App,
) {
    let Some(window) = handle(id, cx) else {
        return;
    };
    let Ok(view) = window.read(cx) else {
        return;
    };
    if !view.state.writes.matches(attempt.id, Phase::Checking) {
        return;
    }
    let request = wire::request(&view.state.link.address, tag, fields);
    let windows = cx.global::<Windows>();
    let Some(entry) = windows.entries.values().find(|entry| entry.id == id) else {
        return;
    };
    match entry.transport {
        Transport::Scoped(scope) => {
            let completion = std::cell::RefCell::new(Some(completion));
            let accepted = windows.authority.is_some_and(|authority| {
                backend::read_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    expected,
                    move |result, cx| {
                        if let Some(completion) = completion.take() {
                            completion(result.ok(), cx);
                        }
                    },
                    cx,
                )
            });
            if !accepted {
                finish(composition, id, &attempt, Finding::Unknown, cx);
            }
        }
        Transport::Ended => finish(composition, id, &attempt, Finding::Unknown, cx),
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => {
            super::review_fixture::read(id, attempt, tag, request, completion, cx)
        }
    }
}

fn finish(
    composition: &crate::Composition,
    id: u64,
    attempt: &Attempt,
    finding: Finding,
    cx: &mut App,
) {
    let mut changed = false;
    super::update(id, cx, |view| {
        let state = &mut view.state;
        if !state.writes.matches(attempt.id, Phase::Checking) {
            return;
        }
        match finding {
            Finding::Confirmed(outcome) => {
                changed = outcome.changes_dashboard();
                state.apply_review_receipt(attempt, *outcome);
            }
            Finding::Unchanged => {
                state.writes.unchanged(attempt.id);
                if matches!(attempt.action, Action::Metadata(_)) {
                    state.revalidate_review_revision();
                }
            }
            Finding::Unknown => state.writes.uncertain(attempt.id),
        }
        state.touch_comments();
    });
    if changed {
        review_flow::refresh_dashboard(composition, cx);
    }
    review_flow::begin(composition, id, cx, |state| state.continue_picker(attempt));
}
