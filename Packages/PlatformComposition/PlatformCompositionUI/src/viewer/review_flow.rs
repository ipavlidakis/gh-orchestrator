use super::{
    Transport, Windows, drive, handle, review::*, review_check, route, state::State, wire,
};
use crate::backend;
use gpui::App;
use platform_composition_core::frontend;
use pull_request_feature_ui::commands::{React, ResolveThread, RouteLink};
use serde_json::Value;
use std::rc::Rc;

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
        "resolve" | "delete-comment" => {
            let Some(target) = value["id"].as_str() else {
                return;
            };
            begin(composition, id, cx, |state| {
                if kind == "resolve" {
                    state.resolve_thread(target.into())
                } else {
                    state.delete_comment(target)
                }
            });
        }
        "task" => {
            let (Some(row), Some(offset), Some(checked), Some(body)) = (
                value["id"].as_str(),
                value["offset"]
                    .as_str()
                    .and_then(|offset| offset.parse().ok()),
                value["checked"].as_str(),
                value["body"].as_str(),
            ) else {
                return;
            };
            begin(composition, id, cx, |state| {
                let attempt = state.set_task(row, offset, checked == "true", body);
                // The page shows the requested state until the next rows arrive.
                state.touch_comments();
                attempt
            });
        }
        "title" => {
            let (Some(title), Some(previous)) =
                (value["title"].as_str(), value["previous"].as_str())
            else {
                return;
            };
            rename(composition, id, title, previous, cx);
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

/// The command of the title dialog.
pub(super) fn rename_command(composition: &crate::Composition) -> React {
    let composition = Rc::downgrade(composition);
    Rc::new(move |id, title, previous, cx| {
        if let Some(composition) = composition.upgrade() {
            rename(&composition, id, title, previous, cx);
        }
    })
}

fn rename(composition: &crate::Composition, id: u64, title: &str, previous: &str, cx: &mut App) {
    begin(composition, id, cx, |state| {
        let attempt = state.edit_title(title, previous);
        // The page locks its title field until the next rows arrive.
        state.touch_comments();
        attempt
    });
}

pub(super) fn line_comment(id: u64, selection: Selection, seen: &str, cx: &mut App) {
    super::update(id, cx, |view| view.state.open_line_comment(selection, seen));
}

pub(super) fn change_lifecycle(
    composition: &crate::Composition,
    id: u64,
    change: LifecycleChange,
    cx: &mut App,
) {
    begin(composition, id, cx, |state| state.change_lifecycle(change));
}

/// The command for a link of a body: the same route as the document of macOS.
pub(super) fn link_command(composition: &crate::Composition) -> RouteLink {
    let composition = Rc::downgrade(composition);
    Rc::new(move |url, cx| {
        if let Some(composition) = composition.upgrade() {
            route(&composition, url, cx);
        }
    })
}

/// The command for a task box of the drawn viewer.
pub(super) fn task_command(composition: &crate::Composition) -> ResolveThread {
    let composition = Rc::downgrade(composition);
    Rc::new(move |id, task, cx| {
        if let Some(composition) = composition.upgrade() {
            set_task(&composition, id, task, cx);
        }
    })
}

/// `number:checked:shown:comment`. `shown` has a 0 or 1 for each task.
fn set_task(composition: &crate::Composition, id: u64, task: &str, cx: &mut App) {
    let mut parts = task.splitn(4, ':');
    let (Some(Ok(number)), Some(checked), Some(shown), Some(row)) = (
        parts.next().map(str::parse::<usize>),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return;
    };
    let shown: Vec<bool> = shown.chars().map(|state| state == '1').collect();
    begin(composition, id, cx, |state| {
        let attempt = state.set_task_number(row, number, checked == "true", &shown);
        state.touch_comments();
        attempt
    });
}

pub(super) fn resolve_thread(
    composition: &crate::Composition,
    id: u64,
    thread: &str,
    cx: &mut App,
) {
    begin(composition, id, cx, |state| {
        state.resolve_thread(thread.into())
    });
}

pub(super) fn react_command(
    composition: &crate::Composition,
) -> pull_request_feature_ui::commands::React {
    let weak = std::rc::Rc::downgrade(composition);
    std::rc::Rc::new(move |id, comment, content, cx| {
        if let Some(composition) = weak.upgrade() {
            begin(&composition, id, cx, |state| state.react(comment, content));
        }
    })
}

pub(super) fn delete_command(
    composition: &crate::Composition,
) -> pull_request_feature_ui::commands::ResolveThread {
    let weak = std::rc::Rc::downgrade(composition);
    std::rc::Rc::new(move |id, comment, cx| {
        if let Some(composition) = weak.upgrade() {
            begin(&composition, id, cx, |state| state.delete_comment(comment));
        }
    })
}

/// Starts one write. `start` returns nothing while another write is pending.
pub(super) fn begin(
    composition: &crate::Composition,
    id: u64,
    cx: &mut App,
    start: impl FnOnce(&mut State) -> Option<Attempt>,
) {
    let attempt = handle(id, cx).and_then(|window| {
        window
            .update(cx, |view, _, cx| {
                let attempt = start(&mut view.state);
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

/// "Check on GitHub…" after a lost answer.
pub(super) fn resume(composition: &crate::Composition, id: u64, cx: &mut App) {
    // A change that the drawn viewer has no sheet for is checked at once.
    let sheetless = pull_request_feature_ui::commands::commands(cx)
        .native_host
        .drawn
        && handle(id, cx)
            .and_then(|window| window.read(cx).ok())
            .is_some_and(|view| {
                !matches!(
                    view.state.writes.pending_target(),
                    Some(
                        Target::Comment
                            | Target::Reply(_)
                            | Target::Line { .. }
                            | Target::Review
                            | Target::Merge(_)
                    )
                )
            });
    if sheetless {
        review_check::confirm(composition, id, cx);
        return;
    }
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
            "remove-annotation" if state.writes.composer == Some(Target::Review) => {
                if let Some(annotation) = value["id"]
                    .as_str()
                    .and_then(|id| uuid::Uuid::parse_str(id).ok())
                {
                    state.remove_review_annotation(annotation);
                }
            }
            "discard" => state.discard_review(),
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
        review_check::confirm(composition, id, cx);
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
            let address = wire::address(&view.state.link.address);
            backend::write_command(address, tag, fields, attempt.id)
        });
    let Some(request) = request else {
        return;
    };
    match entry.transport {
        Transport::Scoped(scope) => {
            let pending = attempt.clone();
            let completed = std::rc::Rc::downgrade(composition);
            let accepted = windows.authority.is_some_and(|authority| {
                backend::write_viewer(
                    composition,
                    &scope,
                    authority,
                    request,
                    attempt.id,
                    expected,
                    move |result, _, cx| {
                        if let Some(composition) = completed.upgrade() {
                            finish_write(&composition, id, pending.clone(), result, cx);
                        }
                    },
                    pull_request_feature_ui::commands::commands(cx).native_host,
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
        // The viewer began no change: its session is over.
        Transport::Ended => {}
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => super::review_fixture::send(composition, id, attempt, request, cx),
    }
}

pub(super) fn finish_write(
    composition: &crate::Composition,
    id: u64,
    attempt: Attempt,
    result: Result<Value, WriteFailure>,
    cx: &mut App,
) {
    let mut changed = false;
    super::update(id, cx, |view| {
        let state = &mut view.state;
        if !state.writes.matches(attempt.id, Phase::Sending) {
            return;
        }
        match result {
            Ok(value) => {
                if let Some(outcome) = attempt.outcome(value) {
                    changed = outcome.changes_dashboard();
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
                // A refused change usually means the shown state is old.
                if stale_diff
                    || matches!(
                        attempt.action,
                        Action::Lifecycle { .. } | Action::Merge(_) | Action::Metadata(_)
                    )
                {
                    state.revalidate_review_revision();
                }
            }
        }
        state.touch_comments();
    });
    if changed {
        refresh_dashboard(composition, cx);
    }
    begin(composition, id, cx, |state| state.continue_picker(&attempt));
}

/// The dashboard shows the title, the draft state and the review requests too.
pub(super) fn refresh_dashboard(composition: &crate::Composition, cx: &mut App) {
    crate::dispatch(composition, frontend::Event::Refresh, cx);
}
