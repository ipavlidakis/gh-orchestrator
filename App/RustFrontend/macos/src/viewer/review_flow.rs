use super::{Transport, Windows, drive, handle, open_browser, review::*, state::Resource, wire};
use crate::backend;
use gh_rust_frontend::viewer::Paging;
use gpui::App;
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

pub(super) fn document_action(id: u64, kind: &str, value: &Value, cx: &mut App) {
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
                send(id, attempt, cx);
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
        "viewed-on-github" => {
            use super::native;
            let Some(path) = value["path"].as_str() else {
                return;
            };
            if let Some(url) = handle(id, cx).and_then(|window| {
                window
                    .update(cx, |view, _, _| {
                        view.state
                            .files
                            .rows
                            .iter()
                            .any(|file| file.path == path)
                            .then(|| {
                                native::digest(path)
                                    .map(|digest| view.state.link.github_file_url(&digest))
                            })
                            .flatten()
                    })
                    .ok()
                    .flatten()
            }) {
                open_browser(&url, cx);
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

pub(super) fn sheet_action(id: u64, generation: u64, value: &Value, cx: &mut App) {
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
                if let Some(index) = value["index"]
                    .as_u64()
                    .and_then(|index| usize::try_from(index).ok())
                    && index < state.writes.formal.annotations.len()
                {
                    if value["kind"] == "remove-annotation" {
                        state.writes.formal.annotations.remove(index);
                    } else if let Some(body) = value["body"].as_str() {
                        state.writes.formal.annotations[index].body = body.to_owned();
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
        send(id, attempt, cx);
    }
    if check {
        confirm(id, cx);
    }
    drive(id, cx);
}

fn send(id: u64, attempt: Attempt, cx: &mut App) {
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
                    &scope,
                    authority,
                    request,
                    attempt.id,
                    expected,
                    move |result, cx| finish_write(id, pending.clone(), result, cx),
                    cx,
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

fn confirm(id: u64, cx: &mut App) {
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
            id,
            operation,
            fields,
            expected,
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
        confirm_resolution(id, attempt, Paging::default(), cx);
    }
}

fn confirm_resolution(id: u64, attempt: Attempt, mut paging: Paging, cx: &mut App) {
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
    read_confirmation(
        id,
        "threads",
        fields,
        "threads",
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
                confirm_resolution(id, pending, paging, cx);
            } else {
                finish_check(id, &pending, None, cx);
            }
        },
        cx,
    );
}

fn read_confirmation(
    id: u64,
    tag: &'static str,
    fields: Value,
    expected: &'static str,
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

pub(super) fn sheet(state: &super::State) -> Value {
    let writes = &state.writes;
    let Some(target) = &writes.composer else {
        return Value::Null;
    };
    let phase = writes.phase();
    let (title, context, submit, add, revision) = match target {
        Target::Reply(id) => (
            "Reply",
            state.write_thread(id).map(|thread| thread.path.clone()),
            "Submit",
            false,
            None,
        ),
        Target::Line {
            selection,
            revision,
        } => (
            "Leave comment",
            Some(format!("{} · {}", selection.path, selection.label())),
            "Post comment",
            state.can_submit_review_draft() && writes.can_annotate(selection, revision),
            Some(revision),
        ),
        Target::Review => (
            "Review pull request",
            None,
            "Submit review",
            false,
            writes.formal.revision.as_ref(),
        ),
        Target::Resolution(_) => ("Thread change", None, "", false, None),
    };
    let formal = *target == Target::Review;
    let stale = revision.is_some_and(|revision| state.review_revision().as_ref() != Some(revision));
    let message = writes.message.as_deref().or_else(|| if stale && phase.is_none() {
        Some(if formal && writes.formal.annotations.is_empty() {
            "The pull request revision changed. Review the current changes before submitting."
        } else if formal {
            "The pull request revision changed. Remove annotations and reselect lines on the current diff."
        } else {
            "The diff changed. Close this sheet and select lines on the current diff."
        })
    } else { None });
    let annotations: Vec<_> = writes.formal.annotations.iter().map(|annotation| json!({
        "selection":annotation.selection,
        "context":format!("{} · {}", annotation.selection.path, annotation.selection.label()),
        "body":annotation.body
    })).collect();
    json!({
        "generation":writes.composer_epoch,
        "title":title,"context":context,"body":writes.body(target),"formal":formal,
        "revision":revision.map(|revision| format!("Base {} · Head {}",
            revision.base_ref_oid.chars().take(8).collect::<String>(), revision.head_ref_oid.chars().take(8).collect::<String>())),
        "editor":!matches!(target, Target::Resolution(_)), "editable":phase.is_none(),
        "events":[state.review_allowed(Event::Comment),state.review_allowed(Event::Approve),state.review_allowed(Event::RequestChanges)],
        "event":writes.formal.event,"annotations":annotations,
        "submit":submit,"canSubmit":state.can_submit_review_draft(),"add":add,
        "check":phase == Some(Phase::Uncertain),"working":matches!(phase, Some(Phase::Sending | Phase::Checking)),
        "stale":stale && formal && phase.is_none(),
        "useRevision":stale && formal && writes.formal.annotations.is_empty() && state.review_revision().is_some(),
        "message":message,
    })
}
