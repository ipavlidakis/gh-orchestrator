//! Reactions on the comments that the viewer has loaded.

use super::*;
use crate::review::{Action, Attempt, Content, Reaction, Reactions, reacted};

impl State {
    /// The groups of a comment and whether the person may react, from the loaded rows.
    fn reactions_of(&self, subject: &str) -> Option<(Option<&serde_json::Value>, bool)> {
        let activity = self.activity.rows.iter().find(|row| row.id == subject);
        if let Some(row) = activity {
            return Some((
                row.reaction_groups.as_ref(),
                row.viewer_can_react == Some(true),
            ));
        }
        let lists = self.replies.values().chain(self.file_replies.values());
        // A thread without a list of replies has only the comments that came with it.
        let threads = self.threads.rows.iter().chain(&self.file_threads.rows);
        lists
            .flat_map(|list| &list.rows)
            .chain(threads.flat_map(|thread| &thread.comments.nodes))
            .find(|row| row.id == subject)
            .map(|row| {
                (
                    row.reaction_groups.as_ref(),
                    row.viewer_can_react == Some(true),
                )
            })
    }

    pub fn can_react(&self, subject: &str) -> bool {
        self.reactions_of(subject).is_some_and(|(_, can)| can)
    }

    /// Adds the reaction, or removes it when the person has it already.
    pub fn react(&mut self, subject: &str, content: &str) -> Option<Attempt> {
        let (content, ..) = Content::ALL
            .into_iter()
            .find(|(name, ..)| *name == content)?;
        let (groups, _) = self.reactions_of(subject)?;
        let reaction = Reaction {
            added: !reacted(groups, content),
            subject: subject.to_owned(),
            content,
        };
        let attempt = self.begin_action(Action::React(reaction))?;
        self.touch_comments();
        Some(attempt)
    }

    pub(super) fn apply_reactions(&mut self, reactions: Reactions) {
        // Reads issued before the receipt cannot bring the old counts back.
        self.retire_review_thread_reads();
        self.active.remove(&Resource::Activity);
        self.activity.fail();
        self.retire_reply_reads(&reactions.id);
        let (groups, can) = (reactions.reaction_groups, reactions.viewer_can_react);
        for row in &mut self.activity.rows {
            if row.id == reactions.id {
                (row.reaction_groups, row.viewer_can_react) = (Some(groups.clone()), Some(can));
            }
        }
        let threads = self.threads.rows.iter_mut();
        let nested = threads
            .chain(&mut self.file_threads.rows)
            .flat_map(|thread| &mut thread.comments.nodes);
        let lists = self.replies.values_mut();
        let listed = lists
            .chain(self.file_replies.values_mut())
            .flat_map(|list| &mut list.rows);
        for row in nested.chain(listed).filter(|row| row.id == reactions.id) {
            (row.reaction_groups, row.viewer_can_react) = (Some(groups.clone()), Some(can));
        }
    }

    /// Cancels the reads of replies of the threads that have this comment.
    fn retire_reply_reads(&mut self, comment: &str) {
        for (threads, replies, resource) in [
            (
                &self.threads,
                &mut self.replies,
                Resource::Replies as fn(String) -> Resource,
            ),
            (
                &self.file_threads,
                &mut self.file_replies,
                Resource::FileReplies,
            ),
        ] {
            for thread in &threads.rows {
                let listed = replies.get(&thread.id).map(|list| &list.rows);
                let mut shown = thread.comments.nodes.iter();
                if shown.any(|row| row.id == comment)
                    || listed.is_some_and(|rows| rows.iter().any(|row| row.id == comment))
                {
                    self.active.remove(&resource(thread.id.clone()));
                    if let Some(list) = replies.get_mut(&thread.id) {
                        list.fail();
                    }
                }
            }
        }
    }
}
