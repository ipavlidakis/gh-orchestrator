//! Comment deletion, task changes and the lifecycle of the pull request.
use super::*;
use crate::review::{
    Action, Attempt, Deletion, EditedText, LifecycleChange, Target, TaskEdit, tasks,
};

/// The kind of an activity row whose body can hold task boxes to press.
fn task_comment_kind(kind: &str) -> Option<CommentKind> {
    match kind {
        "IssueComment" => Some(CommentKind::IssueComment),
        "PullRequestReview" => Some(CommentKind::PullRequestReview),
        _ => None,
    }
}

impl State {
    /// The comment in the active section, if GitHub says the viewer wrote it and may delete it.
    pub(super) fn deletable_comment(&self, id: &str) -> Option<Deletion> {
        let replies = match self.section {
            Section::Files => &self.file_replies,
            Section::Conversation | Section::Comments => &self.replies,
            Section::Checks | Section::Merge => return None,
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

    /// Whether the person can delete this comment now.
    pub fn can_delete(&self, id: &str) -> bool {
        self.deletable_comment(id).is_some()
    }

    /// Every comment that `can_delete` accepts. A caller that asks about all
    /// comments uses this, so that it does not scan all of them for each one.
    pub fn deletable_ids(&self) -> std::collections::HashSet<&str> {
        let replies = match self.section {
            Section::Files => &self.file_replies,
            Section::Conversation | Section::Comments => &self.replies,
            Section::Checks | Section::Merge => return Default::default(),
        };
        let replies = replies.values().flat_map(|list| &list.rows);
        let activity = (self.section == Section::Conversation).then_some(&self.activity.rows);
        let replies = replies
            .filter(|comment| comment.can_delete())
            .map(|c| &c.id);
        let activity = activity
            .into_iter()
            .flatten()
            .filter(|row| row.can_delete());
        replies
            .chain(activity.map(|row| &row.id))
            .map(String::as_str)
            .collect()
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

    /// The changes that fit the current state and the viewer's permissions.
    pub fn lifecycle_changes(&self) -> Vec<LifecycleChange> {
        let Some(summary) = self.summary.as_ref().filter(|summary| summary.id.is_some()) else {
            return Vec::new();
        };
        let open = summary.state == "OPEN";
        let archived = summary.is_archived == Some(true);
        let stages = open
            && summary.viewer_can_update != Some(false)
            && (summary.viewer_did_author == Some(true) || self.can_write());
        // Only writers lock a conversation.
        let triages = self.can_triage();
        LifecycleChange::ALL
            .into_iter()
            .filter(|change| match change {
                LifecycleChange::Unarchive => archived && triages,
                _ if summary.is_read_only() => false,
                LifecycleChange::ReadyForReview => stages && summary.is_draft,
                LifecycleChange::ConvertToDraft => stages && !summary.is_draft,
                LifecycleChange::Close => open && summary.viewer_can_close == Some(true),
                LifecycleChange::Reopen => {
                    summary.state == "CLOSED" && summary.viewer_can_reopen == Some(true)
                }
                LifecycleChange::Archive => {
                    summary.is_archived.is_some() && summary.state != "MERGED" && triages
                }
                LifecycleChange::Lock => summary.locked == Some(false) && self.can_write(),
                LifecycleChange::Unlock => summary.locked == Some(true) && self.can_write(),
            })
            .collect()
    }

    pub fn change_lifecycle(&mut self, change: LifecycleChange) -> Option<Attempt> {
        let summary = self.summary.as_ref()?;
        let expected = LifecycleStatus {
            id: summary.id.clone()?,
            state: summary.state.clone(),
            is_draft: summary.is_draft,
            is_archived: summary.is_archived,
            locked: summary.locked,
        };
        self.begin_action(Action::Lifecycle { change, expected })
    }

    /// Whether GitHub lets the viewer edit the text of one conversation row.
    pub fn can_edit_tasks(&self, row: &str) -> bool {
        if row == "summary" {
            return self.summary.as_ref().is_some_and(|summary| {
                summary.id.is_some() && summary.viewer_can_update == Some(true)
            });
        }
        self.activity.rows.iter().any(|comment| {
            comment.id == row
                && task_comment_kind(&comment.kind).is_some()
                && comment.viewer_can_update == Some(true)
        }) || self
            .replies
            .values()
            .flat_map(|list| &list.rows)
            .any(|comment| comment.id == row && comment.viewer_can_update == Some(true))
    }

    pub fn is_updating_task(&self, row: &str) -> bool {
        matches!(self.writes.pending_target(), Some(Target::Task(active)) if active == row)
    }

    /// The task of `row` that GitHub has yet to confirm: its number in the
    /// order of the body and its new state.
    pub fn pending_task(&self, row: &str) -> Option<(usize, bool)> {
        let edit = self
            .writes
            .pending_task()
            .filter(|edit| edit.row() == row)?;
        let mut found = tasks(&edit.body).into_iter();
        let number = found.position(|task| task.offset == edit.task.offset)?;
        Some((number, !edit.task.checked))
    }

    /// Changes the task that is `number` in the order of its body, if the body
    /// still has the task states that the viewer saw.
    pub fn set_task_number(
        &mut self,
        row: &str,
        number: usize,
        checked: bool,
        shown: &[bool],
    ) -> Option<Attempt> {
        let body = if row == "summary" {
            &self.summary.as_ref()?.body
        } else {
            let activity = self.activity.rows.iter().find(|comment| comment.id == row);
            match activity {
                Some(comment) => &comment.body,
                None => {
                    let mut replies = self.replies.values().flat_map(|list| &list.rows);
                    &replies.find(|comment| comment.id == row)?.body
                }
            }
        };
        let found = tasks(body);
        if !found
            .iter()
            .map(|task| task.checked)
            .eq(shown.iter().copied())
        {
            return None;
        }
        let offset = found.get(number)?.offset;
        let body = body.clone();
        self.set_task(row, offset, checked, &body)
    }

    /// Changes the task at `offset`, if the row still shows the text the viewer saw.
    pub fn set_task(
        &mut self,
        row: &str,
        offset: usize,
        checked: bool,
        body: &str,
    ) -> Option<Attempt> {
        let summary = self.summary.as_ref()?;
        let pull_request = summary.id.as_deref()?;
        let target = |kind| CommentTarget {
            id: row.to_owned(),
            pull_request_id: pull_request.to_owned(),
            kind,
        };
        let (current, comment, last_edited_at) = if row == "summary" {
            (&summary.body, None, None)
        } else if let Some(comment) = self.activity.rows.iter().find(|comment| comment.id == row) {
            (
                &comment.body,
                Some(target(task_comment_kind(&comment.kind)?)),
                comment.last_edited_at,
            )
        } else {
            let comment = self
                .replies
                .values()
                .flat_map(|list| &list.rows)
                .find(|comment| comment.id == row)?;
            (
                &comment.body,
                Some(target(CommentKind::PullRequestReviewComment)),
                comment.last_edited_at,
            )
        };
        let task = tasks(current)
            .into_iter()
            .find(|task| task.offset == offset && task.checked != checked)
            .filter(|_| current == body)?;
        let edit = TaskEdit {
            comment,
            last_edited_at,
            task,
            body: body.to_owned(),
        };
        self.begin_action(Action::Task(edit))
    }

    pub(super) fn apply_task(&mut self, edit: &TaskEdit, text: EditedText) {
        let Some(comment) = &edit.comment else {
            // A summary read that started earlier cannot bring the old text back.
            self.restart(Resource::Summary);
            if let Some(summary) = &mut self.summary {
                summary.body = text.body;
                summary.body_html = text.body_html;
            }
            return;
        };
        if let Some(row) = self
            .activity
            .rows
            .iter_mut()
            .find(|row| row.id == comment.id)
        {
            self.active.remove(&Resource::Activity);
            self.activity.refresh = None;
            row.body = text.body;
            row.body_html = text.body_html;
            row.last_edited_at = text.last_edited_at;
            return;
        }
        self.retire_review_thread_reads();
        for row in self
            .replies
            .values_mut()
            .chain(self.file_replies.values_mut())
            .flat_map(|list| &mut list.rows)
            .filter(|row| row.id == comment.id)
        {
            row.body.clone_from(&text.body);
            row.body_html.clone_from(&text.body_html);
            row.last_edited_at = text.last_edited_at;
        }
    }

    pub(super) fn apply_lifecycle(&mut self, status: LifecycleStatus) {
        if let Some(summary) = &mut self.summary {
            summary.is_draft = status.is_draft;
            summary.state = status.state;
            summary.is_archived = status.is_archived.or(summary.is_archived);
            summary.locked = status.locked.or(summary.locked);
        }
        self.reload_after_status_change();
    }

    pub(super) fn reload_after_status_change(&mut self) {
        self.restart(Resource::Summary);
        // Load the timeline event now, or when Conversation is next shown.
        if self.section == Section::Conversation {
            self.refresh_activity();
        } else {
            self.active.remove(&Resource::Activity);
            self.activity.fail();
            self.activity_stale = self.activity.paging.loaded;
        }
    }
}
