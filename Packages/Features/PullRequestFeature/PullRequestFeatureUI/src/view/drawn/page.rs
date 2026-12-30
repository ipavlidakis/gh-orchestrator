//! The rows of the timeline, as the core states them for the page of the
//! Conversation, so the drawn view leaves nothing out.

use super::super::conversation_native::{Row, RowKind, Source, Verdict};
use crate::state::State;
use pull_request_feature_core::document::page_rows;
use std::collections::{HashMap, HashSet};

/// What the activity filter leaves of the timeline, in the order of the page.
pub(super) fn timeline(state: &State, relative_time: fn(f64) -> String) -> Vec<Source> {
    let (rows, hidden) = page_rows(state, relative_time);
    let mut depths = HashMap::new();
    let mut gone = HashSet::new();
    let mut sources = Vec::with_capacity(rows.len());
    for row in rows.into_iter().filter(|row| row.kind != "summary") {
        let below_gone = row.parent_id.as_ref().is_some_and(|id| gone.contains(id));
        if hidden.contains(&row.id) || below_gone {
            gone.insert(row.id);
            continue;
        }
        let kind = match row.kind.as_str() {
            "commit" => RowKind::Commit,
            "event" => RowKind::Event,
            "thread" => RowKind::Thread,
            "reply" => RowKind::Reply,
            _ => RowKind::Card,
        };
        let parent_depth = row.parent_id.as_ref().and_then(|id| depths.get(id));
        let depth = match kind {
            // A reply stands below the first comment of its thread, not beside it.
            RowKind::Reply => parent_depth.copied().unwrap_or(0),
            _ => parent_depth.map_or(0, |depth| depth + 1),
        };
        depths.insert(row.id.clone(), depth);
        let verdict = match row.review_state.as_deref() {
            _ if row.badge_resolved => Some(Verdict::Resolved),
            Some("APPROVED") => Some(Verdict::Approved),
            Some("CHANGES_REQUESTED") => Some(Verdict::Changes),
            _ => None,
        };
        let threaded = matches!(kind, RowKind::Thread | RowKind::Reply);
        let thread_state = match (row.badge_resolved, row.is_resolved) {
            (false, _) => "Open",
            (true, true) => "Resolved",
            (true, false) => "Outdated",
        };
        let author = row.author.as_ref();
        // A commit of a person without an account has no picture.
        let name = match (author, kind) {
            (Some(author), _) => author.login.clone(),
            (None, RowKind::Commit) => String::new(),
            (None, _) => row.title,
        };
        let author_url = author.and_then(|author| author.url.clone());
        sources.push(Source {
            id: row.id,
            author: name,
            note: row.time,
            // GitHub links an app's account below /apps/.
            bot: author_url
                .as_ref()
                .is_some_and(|url| url.starts_with("https://github.com/apps/")),
            avatar: author.and_then(|author| author.avatar_url.clone()),
            html: row.body_html.unwrap_or_default(),
            markdown: row.body,
            row: Some(Row {
                kind,
                depth,
                parent: row.parent_id,
                open: row.default_expanded,
                url: row.url,
                author_url,
                verb: match kind {
                    RowKind::Event => row.subtitle,
                    RowKind::Card if row.kind == "review" => row.subtitle,
                    _ => String::new(),
                },
                count: row.child_count,
                verdict,
                path: if threaded {
                    row.file_path
                } else {
                    String::new()
                },
                thread: row.thread_id,
                state: if threaded {
                    thread_state.into()
                } else {
                    String::new()
                },
                last: row.is_thread_end,
                more: row.has_more_replies,
            }),
            ..Default::default()
        });
    }
    sources
}
