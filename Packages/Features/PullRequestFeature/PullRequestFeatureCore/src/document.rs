use super::{state::State, wire::Actor};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row<'a> {
    id: &'a str,
    kind: &'static str,
    title: &'a str,
    subtitle: String,
    time: String,
    body: &'a str,
    #[serde(rename = "bodyHTML")]
    body_html: Option<&'a str>,
    url: Option<&'a str>,
    author: Option<&'a Actor>,
    is_summary: bool,
    default_expanded: bool,
    #[serde(flatten)]
    extra: Value,
}

pub fn conversation(state: &State, dark: bool, relative_time: impl Fn(f64) -> String) -> Value {
    let conversation_url = state
        .link
        .canonical_url(gh_presentation::Section::Conversation);
    let mut rows = Vec::new();
    if let Some(summary) = &state.summary {
        rows.push(Row {
            id: "summary",
            kind: "summary",
            title: &summary.title,
            subtitle: String::new(),
            time: String::new(),
            body: &summary.body,
            body_html: summary.body_html.as_deref(),
            url: Some(&conversation_url),
            author: summary.author.as_ref(),
            is_summary: true,
            default_expanded: true,
            extra: json!({"header":{"head":summary.head_ref_name,"base":summary.base_ref_name}}),
        });
    }
    rows.push(Row {
        id: "activity-heading",
        kind: "heading",
        title: "Activity",
        subtitle: String::new(),
        time: String::new(),
        body: "",
        body_html: None,
        url: None,
        author: None,
        is_summary: true,
        default_expanded: true,
        extra: json!({}),
    });
    let groups: std::collections::BTreeMap<_, _> = state
        .activity
        .rows
        .iter()
        .filter(|row| row.kind == "PullRequestReview")
        .map(|row| (row.id.as_str(), row.created_at))
        .collect();
    let mut events = Vec::new();
    for row in &state.activity.rows {
        let (kind, subtitle) = match row.kind.as_str() {
            "PullRequestCommit" => ("commit", "Committed"),
            "PullRequestReview" => (
                "review",
                match row.state.as_deref() {
                    Some("APPROVED") => "approved these changes",
                    Some("CHANGES_REQUESTED") => "requested changes",
                    _ => "reviewed",
                },
            ),
            "IssueComment" => ("comment", "Commented"),
            "MergedEvent" => ("event", "merged this pull request"),
            "ClosedEvent" => ("event", "closed this pull request"),
            "ReopenedEvent" => ("event", "reopened this pull request"),
            "ReadyForReviewEvent" => ("event", "marked ready for review"),
            "ConvertToDraftEvent" => ("event", "converted to draft"),
            _ => ("event", "Updated this pull request"),
        };
        let children = state
            .threads
            .rows
            .iter()
            .filter(|thread| {
                thread
                    .comments
                    .nodes
                    .first()
                    .and_then(|comment| comment.pull_request_review.as_ref())
                    .is_some_and(|review| review.id == row.id)
            })
            .count();
        events.push((
            row.created_at,
            0,
            Row {
                id: &row.id,
                kind,
                title: login(row.author.as_ref()),
                subtitle: subtitle.into(),
                time: relative_time(row.created_at),
                body: &row.body,
                body_html: row.body_html.as_deref(),
                url: row.url.as_deref(),
                author: row.author.as_ref(),
                is_summary: false,
                default_expanded: matches!(kind, "comment" | "review"),
                extra: json!({"childCount":children}),
            },
        ));
    }
    for thread in &state.threads.rows {
        let Some(list) = state.replies.get(&thread.id) else {
            continue;
        };
        let Some(root) = list.rows.first() else {
            continue;
        };
        let parent = root
            .pull_request_review
            .as_ref()
            .map(|review| review.id.as_str())
            .filter(|id| groups.contains_key(id));
        let time = parent.map_or(root.created_at, |id| groups[id]);
        let context = match thread.line {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        for (index, row) in list.rows.iter().enumerate() {
            let first = index == 0;
            let last = index + 1 == list.rows.len();
            events.push((time, index + 1, Row {
                id: &row.id, kind: if first { "thread" } else { "reply" },
                title: login(row.author.as_ref()), subtitle: context.clone(),
                time: relative_time(row.created_at),
                body: &row.body, body_html: row.body_html.as_deref(), url: Some(&row.url), author: row.author.as_ref(),
                is_summary: false, default_expanded: !thread.is_resolved && !thread.is_outdated,
                extra: json!({
                    "parentID": if first { parent } else { Some(root.id.as_str()) },
                    "threadID": thread.id, "filePath": context, "hasMoreReplies": last && list.paging.next.is_some(),
                    "canReply": last && state.writes.phase().is_none() && thread.viewer_can_reply == Some(true),
                    "canResolve": last && state.writes.phase().is_none() && can_resolve(thread),
                    "isThreadEnd": last, "isResolved": thread.is_resolved, "badgeResolved": first && (thread.is_resolved || thread.is_outdated),
                    "childCount": if first { list.rows.len() - 1 } else { 0 }
                }),
            }));
        }
    }
    // Keep each thread and its replies together even when several share a review timestamp.
    events.sort_by(|first, second| {
        first.0.total_cmp(&second.0).then_with(|| {
            let group = |row: &Row<'_>| {
                row.extra
                    .get("threadID")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            group(&first.2)
                .cmp(&group(&second.2))
                .then_with(|| first.1.cmp(&second.1))
        })
    });
    rows.extend(events.into_iter().map(|(_, _, row)| row));
    json!({
        "rows":rows,
        "baseURL":conversation_url,
        "focus":state.comment_focus,
        "navigation":state.comment_navigation,
        "dark":dark,
    })
}

fn login(actor: Option<&Actor>) -> &str {
    actor.map_or("Deleted user", |actor| actor.login.as_str())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InlineCard<'a> {
    id: String,
    thread_id: Option<&'a str>,
    path: &'a str,
    title: &'static str,
    coordinates: String,
    comments: Vec<InlineComment<'a>>,
    has_more: bool,
    can_reply: bool,
    can_resolve: bool,
    is_resolved: bool,
    loading: bool,
    error: Option<&'a str>,
    draft: Option<InlineDraft<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InlineDraft<'a> {
    id: uuid::Uuid,
    body: &'a str,
    can_remove: bool,
}

#[derive(Serialize)]
struct InlineComment<'a> {
    author: &'a str,
    time: String,
    body: &'a str,
    url: &'a str,
}

fn can_resolve(thread: &super::wire::Thread) -> bool {
    if thread.is_resolved {
        thread.viewer_can_unresolve == Some(true)
    } else {
        thread.viewer_can_resolve == Some(true)
    }
}

fn inline_threads<'a>(
    state: &'a State,
    paths: &[String],
    format_time: impl Fn(f64) -> String,
) -> (Vec<Value>, Vec<InlineCard<'a>>) {
    let paths: std::collections::BTreeSet<_> = paths.iter().map(String::as_str).collect();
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
        let side = match thread.diff_side.as_deref() {
            Some("LEFT") => Some(("deletions", "Old")),
            Some("RIGHT") => Some(("additions", "New")),
            _ => None,
        };
        let line = thread
            .line
            .filter(|_| !thread.is_outdated && side.is_some())
            .unwrap_or_default();
        annotations.push(json!({
            "id": id, "path": thread.path, "line": line,
            "side": side.map_or("additions", |side| side.0),
        }));
        let coordinates = thread.line.or(thread.original_line).zip(side).map_or_else(
            String::new,
            |(line, (_, end))| {
                let start_side = match thread.start_diff_side.as_deref() {
                    Some("LEFT") => "Old",
                    Some("RIGHT") => "New",
                    _ => end,
                };
                match thread
                    .start_line
                    .filter(|&start| start != line || start_side != end)
                {
                    Some(start) if start_side != end => {
                        format!("{start_side} line {start} – {end} line {line}")
                    }
                    Some(start) => format!("{end} lines {start}–{line}"),
                    None => format!("{end} line {line}"),
                }
            },
        );
        let resource = super::state::Resource::FileReplies(thread.id.clone());
        cards.push(InlineCard {
            id,
            thread_id: Some(&thread.id),
            path: &thread.path,
            title: if thread.is_outdated {
                "Outdated conversation"
            } else if thread.is_resolved {
                "Resolved conversation"
            } else {
                "Conversation"
            },
            coordinates,
            comments: list
                .rows
                .iter()
                .map(|comment| InlineComment {
                    author: login(comment.author.as_ref()),
                    time: format_time(comment.created_at),
                    body: &comment.body,
                    url: &comment.url,
                })
                .collect(),
            has_more: list.paging.next.is_some(),
            can_reply: state.writes.phase().is_none() && thread.viewer_can_reply == Some(true),
            can_resolve: state.writes.phase().is_none() && can_resolve(thread),
            is_resolved: thread.is_resolved,
            loading: state.loading(&resource),
            error: state.errors.get(&resource).map(String::as_str),
            draft: None,
        });
    }
    for annotation in state.inline_review_annotations() {
        use crate::review::Side;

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
        cards.push(InlineCard {
            id,
            thread_id: None,
            path: &selection.path,
            title: "Pending",
            coordinates: selection.label(),
            comments: Vec::new(),
            has_more: false,
            can_reply: false,
            can_resolve: false,
            is_resolved: false,
            loading: false,
            error: None,
            draft: Some(InlineDraft {
                id: annotation.id,
                body: &annotation.body,
                can_remove: state.writes.phase().is_none(),
            }),
        });
    }
    (annotations, cards)
}

pub struct FileChanges {
    pub reset: bool,
    pub file_offset: usize,
    pub patch_offset: usize,
}

pub fn can_comment(state: &State) -> bool {
    state.writes.phase().is_none() && state.review_allowed(super::review::Event::Comment)
}

pub fn files(
    state: &State,
    paths: &[String],
    dark: bool,
    changes: FileChanges,
    style: &str,
    wraps: bool,
    relative_time: impl Fn(f64) -> String,
) -> Value {
    let target = state.selected.as_ref().and_then(|selection| {
        let lines = selection.lines?;
        Some(json!({
            "id": "viewer-permalink", "path": selection.path, "line": lines.first,
            "side": if lines.left { "deletions" } else { "additions" }
        }))
    });
    let (mut threads, cards) = inline_threads(state, paths, relative_time);
    threads.extend(target.iter().cloned());
    let collapsed: Vec<_> = state
        .files
        .rows
        .iter()
        .filter(|file| state.is_collapsed(file))
        .map(|file| &file.path)
        .collect();
    json!({
        "files": &state.files.rows[changes.file_offset..],
        "patches": &state.patches[changes.patch_offset..],
        "paths": paths,
        "reset": changes.reset,
        "threads": threads,
        "threadCards": cards,
        "canComment": can_comment(state) && state.file_actions_available(),
        "canSetViewed": state.file_actions_available(),
        "viewedStatuses": state.viewed_statuses(),
        "state": {
            "collapsed": collapsed,
            "selectedPath": state.selected.as_ref().map(|selection| &selection.path),
            "navigationRevision": state.navigation,
            "threadID": target.as_ref().map(|_| "viewer-permalink"),
            "focus": state.selected.is_some(),
        },
        "options": {"style":style,"wraps":wraps,"dark":dark}
    })
}

#[cfg(test)]
mod tests;
