//! Comment deletion and the draft state of the pull request.
use super::*;
use crate::review::{Action, Attempt, Deletion, LifecycleChange, Target};

impl State {
    /// The comment in the active section, if GitHub says the viewer wrote it and may delete it.
    pub(super) fn deletable_comment(&self, id: &str) -> Option<Deletion> {
        let replies = match self.section {
            Section::Files => &self.file_replies,
            Section::Conversation => &self.replies,
            Section::Checks => return None,
        };
        let thread = replies.iter().find_map(|(thread, list)| {
            list.rows
                .iter()
                .any(|comment| comment.id == id && comment.can_delete())
                .then(|| thread.clone())
        });
        let top_level = self.section == Section::Conversation
            && self
                .activity
                .rows
                .iter()
                .any(|row| row.id == id && row.can_delete());
        (thread.is_some() || top_level).then(|| Deletion {
            comment: id.to_owned(),
            thread,
        })
    }

    pub fn delete_comment(&mut self, id: &str) -> Option<Attempt> {
        let deletion = self.deletable_comment(id)?;
        let attempt = self.begin_action(Action::Delete(deletion))?;
        self.touch_comments();
        Some(attempt)
    }

    pub fn is_deleting(&self, id: &str) -> bool {
        matches!(self.writes.pending_target(), Some(Target::Deletion(active)) if active == id)
    }

    /// Republishes comment controls after a write starts or settles.
    pub fn touch_comments(&mut self) {
        self.conversation_version += 1;
        self.files_version += 1;
    }

    pub(super) fn remove_comment(&mut self, deletion: &Deletion) {
        // Reads issued before the deletion cannot bring the comment back.
        self.retire_review_thread_reads();
        self.active.remove(&Resource::Activity);
        self.activity.fail();
        self.activity.rows.retain(|row| row.id != deletion.comment);
        let Some(thread) = &deletion.thread else {
            return;
        };
        let mut reload = Vec::new();
        for (resource, threads, replies) in [
            (
                Resource::Replies(thread.clone()),
                &mut self.threads,
                &mut self.replies,
            ),
            (
                Resource::FileReplies(thread.clone()),
                &mut self.file_threads,
                &mut self.file_replies,
            ),
        ] {
            self.active.remove(&resource);
            for row in threads.rows.iter_mut().filter(|row| &row.id == thread) {
                row.comments
                    .nodes
                    .retain(|comment| comment.id != deletion.comment);
            }
            let Some(list) = replies.get_mut(thread) else {
                continue;
            };
            list.fail();
            list.rows.retain(|comment| comment.id != deletion.comment);
            if !list.rows.is_empty() {
                continue;
            }
            if list.paging.next.is_some() {
                // A later reply is now the first comment in this thread.
                list.begin_refresh();
                reload.push(resource);
            } else {
                replies.remove(thread);
                threads.rows.retain(|row| &row.id != thread);
            }
        }
        for resource in reload {
            self.restart(resource);
        }
    }

    /// The one lifecycle change that fits the current state and permissions.
    pub fn lifecycle_change(&self) -> Option<LifecycleChange> {
        let summary = self.summary.as_ref()?;
        let permitted = summary.viewer_did_author == Some(true) || self.can_write();
        (summary.id.is_some()
            && summary.state == "OPEN"
            && summary.is_archived != Some(true)
            && summary.viewer_can_update != Some(false)
            && permitted)
            .then_some(if summary.is_draft {
                LifecycleChange::ReadyForReview
            } else {
                LifecycleChange::ConvertToDraft
            })
    }

    pub fn change_lifecycle(&mut self) -> Option<Attempt> {
        let change = self.lifecycle_change()?;
        let summary = self.summary.as_ref()?;
        let expected = LifecycleStatus {
            id: summary.id.clone()?,
            state: summary.state.clone(),
            is_draft: summary.is_draft,
        };
        self.begin_action(Action::Lifecycle { change, expected })
    }

    pub(super) fn apply_lifecycle(&mut self, status: LifecycleStatus) {
        if let Some(summary) = &mut self.summary {
            summary.is_draft = status.is_draft;
            summary.state = status.state;
        }
        self.restart(Resource::Summary);
        // Load the timeline event now, or when Conversation is next shown.
        if self.section == Section::Conversation {
            self.activity.begin_refresh();
            self.restart(Resource::Activity);
        } else {
            self.active.remove(&Resource::Activity);
            self.activity.fail();
            self.activity.paging.loaded = false;
        }
    }
}
