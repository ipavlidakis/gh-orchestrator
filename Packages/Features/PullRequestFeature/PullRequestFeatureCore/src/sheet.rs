use crate::review::*;
use serde_json::{Value, json};

pub fn sheet(state: &crate::state::State) -> Value {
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
        Target::File { path, revision } => (
            "Comment on file",
            Some(path.clone()),
            "Post comment",
            false,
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
        } else if matches!(target, Target::File { .. }) {
            "The diff changed. Close this sheet and reopen the comment on the current file."
        } else {
            "The diff changed. Close this sheet and select lines on the current diff."
        })
    } else { None });
    let annotations: Vec<_> = writes.formal.annotations.iter().filter(|_| formal).map(|annotation| json!({
        "id":annotation.id,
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
