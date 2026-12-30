mod inline;
mod page;
mod status;

use inline::inline_threads;
pub(crate) use inline::pending_item;
pub use page::{PageRow, page_rows};
pub use status::{StatusAction, check_tint, status, status_action, status_section};

use super::{
    review::{Field, Phase},
    state::State,
    wire::{Activity, Actor, Summary},
};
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
            time: summary.created_at.map(&relative_time).unwrap_or_default(),
            body: &summary.body,
            body_html: summary.body_html.as_deref(),
            url: Some(&conversation_url),
            author: summary.author.as_ref(),
            is_summary: true,
            default_expanded: true,
            extra: tasks(
                state,
                "summary",
                &summary.body,
                header(state, summary, &relative_time),
            ),
        });
    }
    // The time and the place of each review, so that its threads stay below it.
    let groups: std::collections::HashMap<&str, (f64, usize)> = state
        .activity
        .rows
        .iter()
        .rev()
        .enumerate()
        .filter(|(_, row)| row.kind == "PullRequestReview")
        .map(|(place, row)| (row.id.as_str(), (row.created_at, place)))
        .collect();
    let mut events = Vec::new();
    // GitHub returns the oldest event first. Equal times keep the newest first here.
    for row in state.activity.rows.iter().rev() {
        let kind = match row.kind.as_str() {
            "PullRequestCommit" => "commit",
            "PullRequestReview" => "review",
            "IssueComment" => "comment",
            _ => "event",
        };
        let subtitle = event_text(row);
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
            (row.created_at, events.len(), 0., 0),
            Row {
                id: &row.id,
                kind,
                title: login(row.author.as_ref()),
                subtitle,
                time: relative_time(row.created_at),
                body: &row.body,
                body_html: row.body_html.as_deref(),
                url: row.url.as_deref(),
                author: row.author.as_ref(),
                is_summary: false,
                default_expanded: matches!(kind, "comment" | "review"),
                extra: tasks(
                    state,
                    &row.id,
                    &row.body,
                    json!({
                        "childCount": children,
                        "reviewState": row.state,
                        "reactionGroups": row.reaction_groups,
                        "canDelete": row.can_delete(),
                        "isDeleting": state.is_deleting(&row.id),
                    }),
                ),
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
        // A thread without a review follows the rows of its time.
        let (time, place) = parent.map_or((root.created_at, usize::MAX), |id| groups[id]);
        let context = match thread.line {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        for (index, row) in list.rows.iter().enumerate() {
            let first = index == 0;
            let last = index + 1 == list.rows.len();
            events.push(((time, place, root.created_at, index), Row {
                id: &row.id, kind: if first { "thread" } else { "reply" },
                title: login(row.author.as_ref()), subtitle: context.clone(),
                time: relative_time(row.created_at),
                body: &row.body, body_html: row.body_html.as_deref(), url: Some(&row.url), author: row.author.as_ref(),
                is_summary: false, default_expanded: !thread.is_resolved && !thread.is_outdated,
                extra: tasks(state, &row.id, &row.body, json!({
                    "parentID": if first { parent } else { Some(root.id.as_str()) },
                    "threadID": thread.id, "filePath": context, "hasMoreReplies": last && list.paging.next.is_some(),
                    "canReply": last && state.writes.phase().is_none() && thread.viewer_can_reply == Some(true),
                    "canResolve": last && state.writes.phase().is_none() && can_resolve(thread),
                    "isThreadEnd": last, "isResolved": thread.is_resolved, "badgeResolved": first && (thread.is_resolved || thread.is_outdated),
                    "childCount": if first { list.rows.len() - 1 } else { 0 },
                    "canDelete": row.can_delete(), "isDeleting": state.is_deleting(&row.id),
                    "reactionGroups": row.reaction_groups
                })),
            }));
        }
    }
    // Newest first, like GitHub. Each thread stays below its review and keeps its replies in order.
    events.sort_by(|(first, one), (second, other)| {
        second
            .0
            .total_cmp(&first.0)
            .then_with(|| first.1.cmp(&second.1))
            .then_with(|| first.2.total_cmp(&second.2))
            .then_with(|| {
                let thread = |row: &Row<'_>| {
                    let id = row.extra.get("threadID").and_then(Value::as_str);
                    id.unwrap_or("").to_owned()
                };
                thread(one).cmp(&thread(other))
            })
            .then_with(|| first.3.cmp(&second.3))
    });
    rows.extend(events.into_iter().map(|(_, row)| row));
    json!({
        "rows":rows,
        "hidden":state.hidden_activity(),
        "filter":state.activity_filter.map(crate::activity_filter::ActivityFilter::title),
        "baseURL":conversation_url,
        "focus":state.comment_focus,
        "navigation":state.comment_navigation,
        "dark":dark,
    })
}

/// What a timeline row says that its author did.
pub fn event_text(row: &Activity) -> String {
    ref_change(row).unwrap_or_else(|| {
        match row.kind.as_str() {
            "PullRequestCommit" => "Committed",
            "PullRequestReview" => match row.state.as_deref() {
                Some("APPROVED") => "approved these changes",
                Some("CHANGES_REQUESTED") => "requested changes",
                _ => "reviewed",
            },
            "IssueComment" => "Commented",
            "MergedEvent" => "merged this pull request",
            "ClosedEvent" => "closed this pull request",
            "ReopenedEvent" => "reopened this pull request",
            "ReadyForReviewEvent" => "marked ready for review",
            "ConvertToDraftEvent" => "converted to draft",
            _ => "Updated this pull request",
        }
        .to_owned()
    })
}

/// The text of a base change or a force push. GitHub drops commits that no branch has.
fn ref_change(row: &Activity) -> Option<String> {
    if !row.is_ref_change() {
        return None;
    }
    let is_push = row.kind.ends_with("ForcePushedEvent");
    let text = match row.kind.as_str() {
        "BaseRefChangedEvent" => "changed the base branch",
        "AutomaticBaseChangeSucceededEvent" => "changed the base branch automatically",
        "HeadRefForcePushedEvent" => "force-pushed the head branch",
        _ => "force-pushed the base branch",
    };
    let name = |name: &String| -> String {
        if is_push {
            name.chars().take(7).collect()
        } else {
            name.clone()
        }
    };
    let part = |word, value: &Option<String>| {
        value
            .as_ref()
            .map_or_else(String::new, |value| format!(" {word} {}", name(value)))
    };
    Some(format!(
        "{text}{}{}",
        part("from", &row.before),
        part("to", &row.after)
    ))
}

/// The line below the title: the state, who did what, and the two branches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    /// `OPEN`, `DRAFT`, `MERGED` or `CLOSED`.
    pub state: String,
    /// Absent when a merge is known and its event is not loaded.
    pub actor: Option<Actor>,
    /// Stands after the actor and before "into" the base branch.
    pub words: String,
    /// When it was merged.
    pub time: Option<String>,
}

impl Subtitle {
    pub fn label(&self) -> &'static str {
        match self.state.as_str() {
            "DRAFT" => "Draft",
            "MERGED" => "Merged",
            "CLOSED" => "Closed",
            _ => "Open",
        }
    }
}

pub fn subtitle(
    state: &State,
    summary: &Summary,
    relative_time: impl Fn(f64) -> String,
) -> Subtitle {
    let merged = summary.state == "MERGED";
    let event = state
        .activity
        .rows
        .iter()
        .rfind(|row| merged && row.kind == "MergedEvent");
    let actor = if merged {
        event.and_then(|row| row.author.clone())
    } else {
        Some(summary.author.clone().unwrap_or_else(|| Actor {
            login: "Deleted user".into(),
            url: None,
            avatar_url: None,
        }))
    };
    let commits = match summary.timeline_commits.map(|total| total.filtered_count) {
        Some(1) => "1 commit".to_owned(),
        Some(count) => format!("{count} commits"),
        None => String::new(),
    };
    let verb = match (&actor, merged) {
        (None, _) if commits.is_empty() => "Merged",
        (None, _) => "merged",
        (Some(_), true) => "merged",
        (Some(_), false) => "wants to merge",
    };
    let words = if actor.is_none() {
        format!("{commits} {verb}")
    } else {
        format!("{verb} {commits}")
    };
    let draft = summary.is_draft && summary.state == "OPEN";
    Subtitle {
        state: if draft { "DRAFT" } else { &summary.state }.to_owned(),
        actor,
        words: words.trim().to_owned(),
        time: event.map(|row| relative_time(row.created_at)),
    }
}

/// The page header: number, state, commits, branches and the title editor.
fn header(state: &State, summary: &Summary, relative_time: impl Fn(f64) -> String) -> Value {
    let line = subtitle(state, summary, relative_time);
    json!({
        "header": {
            "head": summary.head_ref_name,
            "base": summary.base_ref_name,
            "number": state.link.address.number,
            "state": line.state,
            "stateLabel": line.label(),
            "actor": line.actor,
            "words": line.words,
            "mergedTime": line.time,
        },
        "canEditTitle": state.can_edit(Field::Title),
        "isWriting": state.writes.phase().is_some(),
        "titlePhase": state.edit_phase(Field::Title, None).map(|phase| match phase {
            Phase::Uncertain => "uncertain",
            Phase::Sending | Phase::Checking => "sending",
        }),
    })
}

/// Adds the task markers of one row, and whether the viewer may change them now.
fn tasks(state: &State, row: &str, body: &str, mut extra: Value) -> Value {
    let tasks = super::review::tasks(body);
    if !tasks.is_empty() {
        extra["tasks"] = json!(tasks);
        extra["canEditTasks"] =
            (state.writes.phase().is_none() && state.can_edit_tasks(row)).into();
        extra["isUpdatingTasks"] = state.is_updating_task(row).into();
    }
    extra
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

pub fn can_comment(state: &State) -> bool {
    state.writes.phase().is_none() && state.review_allowed(super::review::Event::Comment)
}

/// The anchors and the contents of the comment cards in the diff.
pub fn inline_cards(
    state: &State,
    paths: &[String],
    relative_time: impl Fn(f64) -> String,
) -> (Vec<Value>, Value) {
    let (anchors, cards) = inline_threads(state, paths, relative_time);
    (anchors, json!(cards))
}

#[cfg(test)]
mod tests;
