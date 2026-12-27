use super::{Transport, Windows, drive, handle, review::*, state::Resource, wire};
use crate::backend;
use gpui::App;
use platform_composition_core::viewer::Paging;
use serde_json::{Value, json};

pub(super) fn open_review(id: u64, cx: &mut App) {
    super::update(id, cx, |view| {
        let state = &mut view.state;
        if state.writes.formal.revision.is_none() {
            state.writes.formal.revision = state.review_revision();
        }
        if state.writes.formal.revision.is_some() {
            state.writes.open(Target::Review);
        }
    });
}

pub(super) fn document_action(
    composition: &crate::Composition,
    id: u64,
    kind: &str,
    value: &Value,
    cx: &mut App,
) {
    match kind {
        "reply" => {
            let Some(thread) = value["id"].as_str() else {
                return;
            };
            super::update(id, cx, |view| {
                if view
                    .state
                    .write_thread(thread)
                    .is_some_and(|thread| thread.viewer_can_reply == Some(true))
                {
                    view.state.writes.open(Target::Reply(thread.into()));
                }
            });
        }
        "resolve" => {
            let Some(thread) = value["id"].as_str() else {
                return;
            };
            let attempt = handle(id, cx).and_then(|window| {
                window
                    .update(cx, |view, _, cx| {
                        let attempt = view.state.resolve_thread(thread.into());
                        cx.notify();
                        attempt
                    })
                    .ok()
                    .flatten()
            });
            if let Some(attempt) = attempt {
                send(composition, id, attempt, cx);
            }
        }
        "line-comment" => {
            let Ok(selection) = serde_json::from_value::<Selection>(value["selection"].clone())
            else {
                return;
            };
            super::update(id, cx, |view| {
                let state = &mut view.state;
                if let Some(revision) = state.review_revision()
                    && state.review_allowed(Event::Comment)
                    && state.line_is_current(&selection, &revision)
                {
                    state.writes.open(Target::Line {
                        selection,
                        revision,
                    });
                }
            });
        }
        "file-comment" => {
            let Some(path) = value["path"].as_str() else {
                return;
            };
            super::update(id, cx, |view| {
                let state = &mut view.state;
                if let Some(revision) = state.review_revision()
                    && state.review_allowed(Event::Comment)
                    && state.file_is_current(path, &revision)
                {
                    state.writes.open(Target::File {
                        path: path.into(),
                        revision,
                    });
                }
            });
        }
        "remove-inline-annotation" => {
            if let Some(annotation) = value["id"]
                .as_str()
                .and_then(|id| uuid::Uuid::parse_str(id).ok())
            {
                super::update(id, cx, |view| {
                    view.state.remove_inline_annotation(annotation)
                });
            }
        }
        _ => {}
    }
}

pub(super) fn resume(id: u64, cx: &mut App) {
    super::update(id, cx, |view| {
        if let Some(target) = view.state.writes.pending_target() {
            view.state.writes.open(target);
        }
    });
}

pub(super) fn sheet_action(
    composition: &crate::Composition,
    id: u64,
    generation: u64,
    value: &Value,
    cx: &mut App,
) {
    let Some(window) = handle(id, cx) else {
        return;
    };
    let Ok((attempt, check)) = window.update(cx, |view, _, cx| {
        let state = &mut view.state;
        let mut attempt = None;
        let mut check = false;
        if state.writes.composer.is_none() || state.writes.composer_epoch != generation {
            return (attempt, check);
        }
        match value["kind"].as_str().unwrap_or_default() {
            "dismiss" => state.writes.dismiss(),
            "submit" => attempt = state.submit_review_draft(),
            "check" => check = true,
            "add-annotation" => state.add_review_annotation(),
            "edit" => {
                if let Some(body) = value["body"].as_str() {
                    state.writes.edit_body(body.to_owned());
                }
            }
            "event"
                if state.writes.phase().is_none()
                    && state.writes.composer == Some(Target::Review) =>
            {
                if let Ok(event) = serde_json::from_value(value["event"].clone())
                    && state.review_allowed(event)
                {
                    state.writes.formal.event = event;
                }
            }
            "remove-annotation" | "edit-annotation"
                if state.writes.phase().is_none()
                    && state.writes.composer == Some(Target::Review) =>
            {
                if let Some(annotation) = value["id"]
                    .as_str()
                    .and_then(|id| uuid::Uuid::parse_str(id).ok())
                {
                    match value["kind"].as_str() {
                        Some("remove-annotation") => {
                            state.update_review_annotation(annotation, None)
                        }
                        Some("edit-annotation") => {
                            if let Some(body) = value["body"].as_str() {
                                state.update_review_annotation(annotation, Some(body.to_owned()));
                            }
                        }
                        _ => {}
                    }
                }
            }
            "use-revision"
                if state.writes.phase().is_none()
                    && state.writes.composer == Some(Target::Review)
                    && state.writes.formal.annotations.is_empty() =>
            {
                state.writes.formal.revision = state.review_revision();
                state.writes.message = None;
            }
            "refresh" if state.writes.phase().is_none() => state.revalidate_review_revision(),
            _ => {}
        }
        cx.notify();
        (attempt, check)
    }) else {
        return;
    };
    if let Some(attempt) = attempt {
        send(composition, id, attempt, cx);
    }
    if check {
        confirm(composition, id, cx);
    }
    drive(composition, id, cx);
}

fn send(composition: &crate::Composition, id: u64, attempt: Attempt, cx: &mut App) {
    let (tag, fields, expected) = attempt.operation();
    let windows = cx.global::<Windows>();
    let Some((_, entry)) = windows.entries.iter().find(|(_, entry)| entry.id == id) else {
        return;
    };
    let request = handle(id, cx)
        .and_then(|window| window.read(cx).ok())
        .map(|view| {
            json!({"write":{"_0":{"viewer":{"_0":{
            "address":wire::address(&view.state.link.address), "operation":{tag:fields}
        }}},"command":attempt.id}})
        });
    let Some(request) = request else {
        return;
    };
    match entry.transport {
        Transport::Scoped(scope) => {
            let pending = attempt.clone();
            let accepted = windows.authority.is_some_and(|authority| {
                backend::write_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    attempt.id,
                    expected,
                    move |result, _, cx| finish_write(id, pending.clone(), result, cx),
                )
            });
            if !accepted {
                finish_write(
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
        Transport::Fixture => super::review_fixture::send(id, attempt, request, cx),
    }
}

pub(super) fn finish_write(
    id: u64,
    attempt: Attempt,
    result: Result<Value, WriteFailure>,
    cx: &mut App,
) {
    super::update(id, cx, |view| {
        let state = &mut view.state;
        if !state.writes.matches(attempt.id, Phase::Sending) {
            return;
        }
        match result {
            Ok(value) => {
                if let Some(outcome) = attempt.outcome(value) {
                    state.apply_review_receipt(&attempt, outcome);
                } else {
                    state.writes.uncertain(attempt.id);
                }
            }
            Err(WriteFailure::Uncertain | WriteFailure::InvalidReceipt) => {
                state.writes.uncertain(attempt.id)
            }
            Err(WriteFailure::Rejected {
                message,
                stale_diff,
            }) => {
                state.writes.reject(attempt.id, message);
                if stale_diff {
                    state.revalidate_review_revision();
                }
            }
        }
    });
}

fn confirm(composition: &crate::Composition, id: u64, cx: &mut App) {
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
    if let Some((operation, fields, expected)) = attempt.confirmation() {
        let pending = attempt.clone();
        read_confirmation(
            composition,
            id,
            (operation, fields, expected),
            attempt,
            move |value, cx| {
                finish_check(
                    id,
                    &pending,
                    value.and_then(|value| pending.outcome(value)),
                    cx,
                )
            },
            cx,
        );
    } else {
        confirm_resolution(composition, id, attempt, Paging::default(), cx);
    }
}

fn confirm_resolution(
    composition: &crate::Composition,
    id: u64,
    attempt: Attempt,
    mut paging: Paging,
    cx: &mut App,
) {
    let Action::Resolve { thread, resolved } = &attempt.action else {
        return;
    };
    let Some(window) = handle(id, cx) else {
        return;
    };
    let Ok(view) = window.read(cx) else {
        return;
    };
    if view.state.loading(&Resource::Threads) || view.state.loading(&Resource::FileThreads) {
        finish_check(id, &attempt, None, cx);
        return;
    }
    let thread = thread.clone();
    let resolved = *resolved;
    let cursor = paging.next.clone();
    let fields = cursor
        .as_ref()
        .map_or_else(|| json!({}), |after| json!({"after":after}));
    let pending = attempt.clone();
    let next_page_state = std::rc::Rc::downgrade(composition);
    read_confirmation(
        composition,
        id,
        ("threads", fields, "threads"),
        attempt,
        move |value, cx| {
            let Some(page) = value
                .and_then(|value| serde_json::from_value::<wire::Page<wire::Thread>>(value).ok())
            else {
                finish_check(id, &pending, None, cx);
                return;
            };
            if let Some(found) = page.nodes.iter().find(|candidate| candidate.id == thread) {
                let outcome = (found.is_resolved == resolved)
                    .then(|| Confirmed::Resolution(Resolution::from_thread(found)));
                finish_check(id, &pending, outcome, cx);
            } else if paging.accept(
                cursor.is_none(),
                page.page_info.has_next_page,
                page.page_info.end_cursor,
                80,
            ) && paging.next.is_some()
            {
                if let Some(composition) = next_page_state.upgrade() {
                    confirm_resolution(&composition, id, pending, paging, cx);
                }
            } else {
                finish_check(id, &pending, None, cx);
            }
        },
        cx,
    );
}

fn read_confirmation(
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
                finish_check(id, &attempt, None, cx);
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => super::review_fixture::read(id, attempt, request, completion, cx),
    }
}

fn finish_check(id: u64, attempt: &Attempt, outcome: Option<Confirmed>, cx: &mut App) {
    super::update(id, cx, |view| {
        let state = &mut view.state;
        if state.writes.matches(attempt.id, Phase::Checking) {
            if let Some(outcome) = outcome {
                state.apply_review_receipt(attempt, outcome);
            } else {
                state.writes.uncertain(attempt.id);
            }
        }
    });
}
