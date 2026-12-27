//! Comment cards shown inside the diff and in the review panel.
use super::{can_resolve, login};
use crate::{
    review::{Annotation, Selection, Side},
    state::{Resource, State},
    wire::{Actor, Comment, Thread},
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InlineCard<'a> {
    id: String,
    pub(super) thread_id: Option<&'a str>,
    path: &'a str,
    pub(super) heading: &'static str,
    pub(super) location: String,
    status: Option<&'static str>,
    pub(super) label: String,
    pub(super) comments: Vec<InlineComment<'a>>,
    pub(super) has_more: bool,
    can_reply: bool,
    can_resolve: bool,
    is_resolved: bool,
    loading: bool,
    error: Option<&'a str>,
    is_pending: bool,
}

/// The presentation shared by published and pending comments.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InlineComment<'a> {
    pub id: String,
    pub author: &'a str,
    #[serde(rename = "avatarURL")]
    pub avatar_url: Option<String>,
    pub time: String,
    pub badges: Vec<&'static str>,
    pub body: &'a str,
    pub url: Option<&'a str>,
    pub can_delete: bool,
    pub is_deleting: bool,
}

/// Where a comment sits. `short` follows GitHub: R is the new side, L the old.
struct Place {
    heading: &'static str,
    short: String,
    spoken: String,
}

fn place(start: Option<(Side, u32)>, end: Option<(Side, u32)>) -> Place {
    let short = |(side, line): (Side, u32)| match side {
        Side::Left => format!("L{line}"),
        Side::Right => format!("R{line}"),
    };
    let spoken = |(side, line): (Side, u32)| match side {
        Side::Left => format!("old line {line}"),
        Side::Right => format!("new line {line}"),
    };
    let Some(end) = end else {
        return Place {
            heading: "Comment on this file",
            short: String::new(),
            spoken: "Comment on this file".into(),
        };
    };
    match start.filter(|start| *start != end) {
        Some(start) => Place {
            heading: "Comment on lines",
            short: format!("{} to {}", short(start), short(end)),
            spoken: format!("Comment on {} to {}", spoken(start), spoken(end)),
        },
        None => Place {
            heading: "Comment on line",
            short: short(end),
            spoken: format!("Comment on {}", spoken(end)),
        },
    }
}

fn side(value: Option<&str>) -> Option<Side> {
    match value {
        Some("LEFT") => Some(Side::Left),
        Some("RIGHT") => Some(Side::Right),
        _ => None,
    }
}

fn thread_place(thread: &Thread) -> Place {
    let end = side(thread.diff_side.as_deref()).zip(thread.line.or(thread.original_line));
    let start = end.and_then(|(end_side, _)| {
        let start_side = side(thread.start_diff_side.as_deref()).unwrap_or(end_side);
        Some((start_side, thread.start_line?))
    });
    place(start, end)
}

fn selection_place(selection: &Selection) -> Place {
    place(
        Some((selection.start_side, selection.start)),
        Some((selection.end_side, selection.end)),
    )
}

/// Badges follow GitHub: the repository relationship first, then authorship.
fn badges(comment: &Comment, pull_request_author: Option<&Actor>) -> Vec<&'static str> {
    let association = match comment.author_association.as_deref() {
        Some("OWNER") => Some("Owner"),
        Some("MEMBER") => Some("Member"),
        Some("COLLABORATOR") => Some("Collaborator"),
        Some("CONTRIBUTOR") => Some("Contributor"),
        Some("FIRST_TIME_CONTRIBUTOR" | "FIRST_TIMER") => Some("First-time contributor"),
        _ => None,
    };
    let wrote_pull_request = comment
        .author
        .as_ref()
        .zip(pull_request_author)
        .is_some_and(|(comment, author)| comment.login == author.login);
    association
        .into_iter()
        .chain(wrote_pull_request.then_some("Author"))
        .collect()
}

pub(super) fn published<'a>(
    state: &State,
    comment: &'a Comment,
    format_time: &impl Fn(f64) -> String,
) -> InlineComment<'a> {
    let author = state
        .summary
        .as_ref()
        .and_then(|summary| summary.author.as_ref());
    InlineComment {
        id: comment.id.clone(),
        author: login(comment.author.as_ref()),
        avatar_url: comment
            .author
            .as_ref()
            .and_then(|author| author.avatar_url.clone()),
        time: format_time(comment.created_at),
        badges: badges(comment, author),
        body: &comment.body,
        url: Some(&comment.url),
        can_delete: state.writes.phase().is_none() && comment.can_delete(),
        is_deleting: state.is_deleting(&comment.id),
    }
}

/// An unsent comment, drawn like a published one.
pub fn pending<'a>(state: &'a State, annotation: &'a Annotation) -> InlineComment<'a> {
    let viewer = state.viewer.as_deref();
    InlineComment {
        id: annotation.id.to_string(),
        author: viewer.unwrap_or("You"),
        avatar_url: viewer
            .filter(|login| {
                login
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
            .map(|login| format!("https://github.com/{login}.png?size=56")),
        time: String::new(),
        badges: vec!["Pending"],
        body: &annotation.body,
        url: None,
        can_delete: state.writes.phase().is_none(),
        is_deleting: false,
    }
}

/// A pending comment with its file, line and diff rows for the review panel.
pub fn pending_item(state: &State, annotation: &Annotation) -> Value {
    let selection = &annotation.selection;
    json!({
        "path": selection.path,
        "line": if selection.start == selection.end && selection.start_side == selection.end_side {
            format!("Line {}", selection.end)
        } else {
            format!("Lines {} to {}", selection.start, selection.end)
        },
        "label": format!("{}, {}", selection.path, selection_place(selection).spoken),
        "rows": annotation.context,
        "comment": pending(state, annotation),
    })
}

pub(super) fn inline_threads<'a>(
    state: &'a State,
    paths: &[String],
    format_time: impl Fn(f64) -> String,
) -> (Vec<Value>, Vec<InlineCard<'a>>) {
    let paths: std::collections::BTreeSet<_> = paths.iter().map(String::as_str).collect();
    let writable = state.writes.phase().is_none();
    let mut annotations = Vec::new();
    let mut cards = Vec::new();
    for thread in &state.file_threads.rows {
        if !paths.contains(thread.path.as_str()) {
            continue;
        }
        let Some(list) = state.file_replies.get(&thread.id) else {
            continue;
        };
        if list.rows.is_empty() {
            continue;
        }
        let id = format!("file-thread:{}", thread.id);
        let side = side(thread.diff_side.as_deref());
        let line = thread
            .line
            .filter(|_| !thread.is_outdated && side.is_some())
            .unwrap_or_default();
        annotations.push(json!({
            "id": id, "path": thread.path, "line": line,
            "side": if side == Some(Side::Left) { "deletions" } else { "additions" },
        }));
        let place = thread_place(thread);
        let status = if thread.is_outdated {
            Some("Outdated")
        } else {
            thread.is_resolved.then_some("Resolved")
        };
        let resource = Resource::FileReplies(thread.id.clone());
        cards.push(InlineCard {
            id,
            thread_id: Some(&thread.id),
            path: &thread.path,
            heading: place.heading,
            location: place.short,
            status,
            label: status.map_or_else(
                || place.spoken.clone(),
                |status| format!("{}, {status}", place.spoken),
            ),
            comments: list
                .rows
                .iter()
                .map(|comment| published(state, comment, &format_time))
                .collect(),
            has_more: list.paging.next.is_some(),
            can_reply: writable && thread.viewer_can_reply == Some(true),
            can_resolve: writable && can_resolve(thread),
            is_resolved: thread.is_resolved,
            loading: state.loading(&resource),
            error: state.errors.get(&resource).map(String::as_str),
            is_pending: false,
        });
    }
    for annotation in state.inline_review_annotations() {
        let selection = &annotation.selection;
        if !paths.contains(selection.path.as_str()) {
            continue;
        }
        let id = format!("pending-review:{}", annotation.id);
        annotations.push(json!({
            "id": id, "path": selection.path, "line": selection.end,
            "side": if selection.end_side == Side::Left { "deletions" } else { "additions" },
            "lineOnly": true,
        }));
        let place = selection_place(selection);
        cards.push(InlineCard {
            id,
            thread_id: None,
            path: &selection.path,
            heading: place.heading,
            location: place.short,
            status: None,
            label: format!("{}, Pending", place.spoken),
            comments: vec![pending(state, annotation)],
            has_more: false,
            can_reply: false,
            can_resolve: false,
            is_resolved: false,
            loading: false,
            error: None,
            is_pending: true,
        });
    }
    (annotations, cards)
}
