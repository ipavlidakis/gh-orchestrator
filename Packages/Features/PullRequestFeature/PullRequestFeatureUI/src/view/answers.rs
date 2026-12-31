//! What the person may do with the comments and threads of the drawn Conversation.

use super::conversation_native::{Answers, CommentMenu, Reactions, ThreadActions};
use super::*;
use crate::review::{Content, Target};
use crate::{host::Writes, state::State};
use serde_json::Value;
use std::{collections::BTreeMap, rc::Rc};

impl Viewer {
    /// Gives the drawn Conversation what the person may do now.
    pub(super) fn sync_answers(&self, cx: &mut Context<Self>) {
        let Some((_, view)) = &self.conversation_view else {
            return;
        };
        let answers = answers(&self.state, self.host.writes, self.id);
        view.update(cx, |view, cx| view.set_answers(Rc::new(answers), cx));
    }
}

/// What the person may do with the loaded comments and threads.
pub(super) fn answers(state: &State, writes: Writes, viewer: u64) -> Answers {
    let idle = state.writes.phase().is_none() && !state.ended;
    let reactions = |groups: Option<&Value>, can: Option<bool>| Reactions {
        groups: shown(groups),
        can_react: writes.react && can == Some(true),
    };
    let cards = state.activity.rows.iter().map(|row| {
        let reactions = reactions(row.reaction_groups.as_ref(), row.viewer_can_react);
        (row.id.clone(), reactions)
    });
    let threads = || state.threads.rows.iter().chain(&state.file_threads.rows);
    let listed = || state.replies.values().chain(state.file_replies.values());
    let nested = threads().flat_map(|thread| &thread.comments.nodes);
    let replies = listed().flat_map(|list| &list.rows);
    let comments = nested.chain(replies).map(|row| {
        let reactions = reactions(row.reaction_groups.as_ref(), row.viewer_can_react);
        (row.id.clone(), reactions)
    });
    // A later entry wins: a loaded reply is newer than the one with its thread.
    let comments: BTreeMap<_, _> = cards.chain(comments).collect();
    let urls = state
        .activity
        .rows
        .iter()
        .map(|row| (&row.id, row.url.clone()));
    let nested = threads().flat_map(|thread| &thread.comments.nodes);
    let replies = listed().flat_map(|list| &list.rows);
    let nested = nested
        .chain(replies)
        .map(|row| (&row.id, Some(row.url.clone())));
    // One pass: `can_delete` for each comment would make each frame quadratic.
    let deletable = state.deletable_ids();
    let menus = urls
        .chain(nested)
        .filter_map(|(id, url)| {
            let can_delete = writes.delete && deletable.contains(id.as_str());
            let url = url.filter(|url| !url.is_empty());
            if url.is_none() && !can_delete {
                return None;
            }
            let menu = CommentMenu {
                url,
                can_delete,
                permalink: false,
                deleting: state.is_deleting(id),
                unconfirmed: state.writes.phase() == Some(crate::review::Phase::Uncertain),
            };
            Some((id.clone(), menu))
        })
        .collect();
    let threads = threads().map(|thread| {
        let allowed = |change: Option<bool>| change == Some(true);
        let resolve = match thread.is_resolved {
            true => allowed(thread.viewer_can_unresolve).then_some("Unresolve conversation"),
            false => allowed(thread.viewer_can_resolve).then_some("Resolve conversation"),
        };
        let pending = state.writes.pending_target();
        let actions = ThreadActions {
            reply: writes.discuss && allowed(thread.viewer_can_reply),
            resolve: resolve.filter(|_| writes.resolve),
            resolving: pending == Some(Target::Resolution(thread.id.clone())),
            unconfirmed: state.writes.phase() == Some(crate::review::Phase::Uncertain),
        };
        (thread.id.clone(), actions)
    });
    Answers {
        viewer,
        idle,
        comments,
        menus,
        threads: threads.collect(),
    }
}

/// The groups that someone is in, in the order GitHub gives them.
fn shown(groups: Option<&Value>) -> Vec<(&'static str, u64, bool)> {
    let groups = groups.and_then(Value::as_array).into_iter().flatten();
    groups
        .filter_map(|group| {
            let content = Content::ALL
                .into_iter()
                .find(|one| group["content"] == one.0)?;
            let count = group["reactors"]["totalCount"]
                .as_u64()
                .filter(|count| *count > 0)?;
            Some((content.0, count, group["viewerHasReacted"] == true))
        })
        .collect()
}
