use crate::{document::pending_item, review::*, state::State};
use serde_json::{Value, json};

struct Composer<'a> {
    title: &'static str,
    context: Option<String>,
    submit: &'static str,
    add: bool,
    revision: Option<&'a super::wire::Revision>,
}

pub fn sheet(state: &State) -> Value {
    let writes = &state.writes;
    let Some(target) = &writes.composer else {
        return Value::Null;
    };
    let phase = writes.phase();
    let composer = |title, submit| Composer {
        title,
        context: None,
        submit,
        add: false,
        revision: None,
    };
    let Composer {
        title,
        context,
        submit,
        add,
        revision,
    } = match target {
        Target::Comment => Composer {
            context: Some(format!("#{}", state.link.address.number)),
            ..composer("Add a comment", "Comment")
        },
        Target::Reply(id) => Composer {
            context: state.write_thread(id).map(|thread| thread.path.clone()),
            ..composer("Reply", "Submit")
        },
        Target::Line {
            selection,
            revision,
        } => Composer {
            context: Some(format!("{} · {}", selection.path, selection.label())),
            add: state.can_submit_review_draft() && writes.can_annotate(selection, revision),
            revision: Some(revision),
            ..composer("Leave comment", "Post comment")
        },
        Target::Review => Composer {
            revision: writes.formal.revision.as_ref(),
            ..composer("Finish your review", "Submit review")
        },
        Target::Reaction(_) => composer("Reaction", ""),
        Target::Resolution(_) => composer("Thread change", ""),
        Target::Deletion(_) => composer("Delete comment", ""),
        Target::Lifecycle(_) => composer("Pull request status", ""),
        Target::Merge(request) => Composer {
            context: state.summary.as_ref().map(|summary| {
                format!(
                    "{} → {} · {}",
                    summary.head_ref_name,
                    request.expected_base_ref_name,
                    request
                        .expected_head_oid
                        .chars()
                        .take(7)
                        .collect::<String>()
                )
            }),
            ..composer(request.title(), request.title())
        },
        Target::Task(_) => composer("Task", ""),
        Target::Metadata(field) => composer(field.title(), ""),
    };
    let formal = *target == Target::Review;
    let stale = revision.is_some_and(|revision| state.review_revision().as_ref() != Some(revision));
    let explanation = match target {
        Target::Merge(request) if state.can_submit_review_draft() => Some(request.explanation()),
        Target::Merge(_) if phase.is_none() && state.refreshing() => {
            Some("Loading the current state from GitHub…".to_owned())
        }
        Target::Merge(_) if phase.is_none() => Some(
            "The pull request changed. Close this sheet and review the current state.".to_owned(),
        ),
        _ => None,
    };
    let blocked = (*target == Target::Comment && phase.is_none())
        .then(|| state.comment_block())
        .flatten();
    // An ended session is the reason for everything else, so it comes first.
    let ended = state.ended.then_some(crate::state::ENDED);
    let message = ended.or(writes.message.as_deref()).or(explanation.as_deref()).or(blocked).or_else(|| if stale && phase.is_none() {
        Some(if formal && writes.formal.annotations.is_empty() {
            "The pull request revision changed. Review the current changes before submitting."
        } else if formal {
            "The pull request revision changed. Delete the pending comments and add them again on the current diff."
        } else {
            "The diff changed. Close this sheet and select lines on the current diff."
        })
    } else { None });
    json!({
        "generation":writes.composer_epoch,
        "title":title,"context":context,"body":writes.body(target),
        "review":formal.then(|| review(state)),
        "revision":revision.map(|revision| format!("Base {} · Head {}",
            revision.base_ref_oid.chars().take(8).collect::<String>(), revision.head_ref_oid.chars().take(8).collect::<String>())),
        "editor":matches!(target, Target::Comment | Target::Reply(_) | Target::Line { .. } | Target::Review), "editable":phase.is_none(),
        "submit":submit,"canSubmit":state.can_submit_review_draft(),"add":add,
        "check":phase == Some(Phase::Uncertain) && !state.ended,"working":matches!(phase, Some(Phase::Sending | Phase::Checking)),
        "stale":stale && formal && phase.is_none(),
        "useRevision":stale && formal && writes.formal.annotations.is_empty() && state.review_revision().is_some(),
        "message":message,
    })
}

/// The outcome choices and pending comments of the formal review.
fn review(state: &State) -> Value {
    let formal = &state.writes.formal;
    let own = state
        .summary
        .as_ref()
        .is_some_and(|summary| summary.viewer_did_author == Some(true));
    let choice = |event, title: &str, detail: &str, own_detail: &str| {
        let enabled = state.review_allowed(event);
        json!({
            "event": event,
            "title": title,
            "detail": if enabled {
                detail
            } else if own && event != Event::Comment {
                own_detail
            } else {
                "This pull request does not accept this review from your account."
            },
            "enabled": enabled,
        })
    };
    json!({
        "event": formal.event,
        "choices": [
            choice(
                Event::Comment,
                "Comment",
                "Submit general feedback without explicit approval.",
                "",
            ),
            choice(
                Event::Approve,
                "Approve",
                "Submit feedback and approve merging these changes.",
                "Pull request authors can’t approve their own pull requests.",
            ),
            choice(
                Event::RequestChanges,
                "Request changes",
                "Submit feedback suggesting changes.",
                "Pull request authors can’t request changes on their own pull requests.",
            ),
        ],
        "pending": formal
            .annotations
            .iter()
            .map(|annotation| pending_item(state, annotation))
            .collect::<Vec<_>>(),
        "canDiscard": state.writes.phase().is_none() && !formal.is_empty(),
    })
}
