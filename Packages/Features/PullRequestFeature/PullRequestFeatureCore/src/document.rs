mod inline;

use inline::inline_threads;
pub(crate) use inline::pending_item;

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
                extra: json!({
                    "childCount": children,
                    "canDelete": row.can_delete(),
                    "isDeleting": state.is_deleting(&row.id),
                }),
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
                    "childCount": if first { list.rows.len() - 1 } else { 0 },
                    "canDelete": row.can_delete(), "isDeleting": state.is_deleting(&row.id)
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

fn can_resolve(thread: &super::wire::Thread) -> bool {
    if thread.is_resolved {
        thread.viewer_can_unresolve == Some(true)
    } else {
        thread.viewer_can_resolve == Some(true)
    }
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
        "canSetViewed": state.file_viewed_available(),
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
