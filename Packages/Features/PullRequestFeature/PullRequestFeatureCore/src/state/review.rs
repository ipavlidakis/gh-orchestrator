use super::*;
use crate::review::{
    Action, Annotation, Attempt, Confirmed, DiffRow, Event, Selection, Side, Target,
};

impl State {
    pub fn review_revision(&self) -> Option<Revision> {
        let revision = self.summary.as_ref()?.revision()?;
        if revision.id.is_empty()
            || revision.base_ref_oid.is_empty()
            || revision.head_ref_oid.is_empty()
            || self.errors.contains_key(&Resource::Summary)
            || (self.section == Section::Files && self.revision.as_ref() != Some(&revision))
        {
            return None;
        }
        Some(revision)
    }

    pub fn review_allowed(&self, event: Event) -> bool {
        self.summary.as_ref().is_some_and(|summary| {
            summary.state == "OPEN"
                && !summary.is_read_only()
                && (summary.locked == Some(false) || self.can_write())
                && (event == Event::Comment || summary.viewer_did_author == Some(false))
        })
    }

    pub fn can_write(&self) -> bool {
        self.summary
            .as_ref()
            .and_then(|summary| summary.repository.as_ref())
            .filter(|repository| repository.is_archived != Some(true))
            .and_then(|repository| repository.viewer_permission.as_deref())
            .is_some_and(|permission| matches!(permission, "WRITE" | "MAINTAIN" | "ADMIN"))
    }

    pub fn write_thread(&self, id: &str) -> Option<&Thread> {
        let (resource, list) = match self.section {
            Section::Files if self.review_revision().is_some() && self.files.refresh.is_none() => {
                (Resource::FileThreads, &self.file_threads)
            }
            Section::Conversation | Section::Comments => (Resource::Threads, &self.threads),
            _ => return None,
        };
        if self.loading(&resource) || self.errors.contains_key(&resource) {
            return None;
        }
        list.rows.iter().find(|thread| thread.id == id)
    }

    fn file_is_current(&self, path: &str, revision: &Revision) -> bool {
        self.section == Section::Files
            && self.has_current_file_revision(revision)
            && self.files.rows.iter().any(|file| file.path == path)
    }

    pub(super) fn has_current_file_revision(&self, revision: &Revision) -> bool {
        self.revision.as_ref() == Some(revision)
            && self.review_revision().as_ref() == Some(revision)
            && self.files.refresh.is_none()
            && !self.loading(&Resource::Summary)
            && !self.errors.contains_key(&Resource::Files)
    }

    pub fn line_is_current(&self, selection: &Selection, revision: &Revision) -> bool {
        if !self.file_is_current(&selection.path, revision) || !selection.valid() {
            return false;
        }
        let Some(patch) = self.file_patch(&selection.path) else {
            return false;
        };
        let endpoint = |side, line| Lines {
            left: side == Side::Left,
            first: line,
            last: line,
        };
        contains_lines(patch, endpoint(selection.start_side, selection.start))
            && contains_lines(patch, endpoint(selection.end_side, selection.end))
    }

    /// Opens the sheet for a comment on lines of the patch that the person saw. A newer patch can
    /// have other code on the same lines.
    pub fn open_line_comment(&mut self, selection: Selection, seen: &str) {
        if let Some(revision) = self.review_revision()
            && self.review_allowed(Event::Comment)
            && self.file_patch(&selection.path) == Some(seen)
            && self.line_is_current(&selection, &revision)
        {
            self.writes.open(Target::Line {
                selection,
                revision,
            });
        }
    }

    fn file_patch(&self, path: &str) -> Option<&str> {
        self.patches
            .iter()
            .find(|patch| patch.filename == path)?
            .patch
            .as_deref()
    }

    fn draft_action(&self, known_ids: BTreeSet<String>) -> Option<Action> {
        match self.writes.composer {
            Some(Target::Comment) => self.comment_action(known_ids),
            _ => self.writes.draft_action(known_ids),
        }
    }

    pub fn can_submit_review_draft(&self) -> bool {
        self.writes.phase().is_none()
            && self
                .draft_action(BTreeSet::new())
                .is_some_and(|action| self.allows_review_action(&action))
    }

    fn allows_review_action(&self, action: &Action) -> bool {
        if self.ended {
            return false;
        }
        match action {
            Action::Comment { .. } => self.comment_block().is_none(),
            Action::React(reaction) => self.can_react(&reaction.subject),
            Action::Reply { thread, .. } => self
                .write_thread(thread)
                .is_some_and(|thread| thread.viewer_can_reply == Some(true)),
            Action::Line {
                selection,
                revision,
                ..
            } => self.review_allowed(Event::Comment) && self.line_is_current(selection, revision),
            Action::Review(submission) => {
                !self.loading(&Resource::Summary)
                    && self.review_allowed(self.writes.formal.event)
                    && self.review_revision().as_ref() == Some(&submission.revision)
            }
            Action::Resolve { thread, resolved } => {
                self.write_thread(thread).is_some_and(|thread| {
                    thread.is_resolved != *resolved
                        && if *resolved {
                            thread.viewer_can_resolve == Some(true)
                        } else {
                            thread.viewer_can_unresolve == Some(true)
                        }
                })
            }
            Action::Delete(deletion) => self.deletable_comment(&deletion.comment).is_some(),
            Action::Lifecycle { change, .. } => self.lifecycle_changes().contains(change),
            Action::Merge(request) => self.permits_merge(request),
            Action::Task(edit) => self.can_edit_tasks(edit.row()),
            Action::Metadata(edit) => self.allows_edit(edit),
        }
    }

    /// Begins one write, unless its permissions changed or another write is pending.
    pub(super) fn begin_action(&mut self, action: Action) -> Option<Attempt> {
        if !self.allows_review_action(&action) {
            return None;
        }
        self.writes.begin(action)
    }

    pub fn submit_review_draft(&mut self) -> Option<Attempt> {
        let mut known = BTreeSet::new();
        match self.writes.composer.as_ref()? {
            Target::Comment => {
                known.extend(self.activity.rows.iter().map(|row| row.id.clone()));
            }
            Target::Reply(id) => {
                for list in [&self.replies, &self.file_replies] {
                    if let Some(replies) = list.get(id) {
                        known.extend(replies.rows.iter().map(|comment| comment.id.clone()));
                    }
                }
            }
            target => {
                let path = match target {
                    Target::Line { selection, .. } => &selection.path,
                    _ => "",
                };
                for thread in self
                    .threads
                    .rows
                    .iter()
                    .chain(&self.file_threads.rows)
                    .filter(|thread| thread.path == path)
                {
                    known.extend(
                        thread
                            .comments
                            .nodes
                            .iter()
                            .map(|comment| comment.id.clone()),
                    );
                }
            }
        }
        let action = self.draft_action(known)?;
        self.begin_action(action)
    }

    pub fn resolve_thread(&mut self, id: String) -> Option<Attempt> {
        let action = Action::Resolve {
            resolved: !self.write_thread(&id)?.is_resolved,
            thread: id,
        };
        let attempt = self.begin_action(action)?;
        self.touch_comments();
        Some(attempt)
    }

    pub fn add_review_annotation(&mut self) {
        if let Some(Target::Line {
            selection,
            revision,
        }) = self.writes.composer.as_ref()
            && self.review_allowed(Event::Comment)
            && self.line_is_current(selection, revision)
        {
            let context = self
                .file_patch(&selection.path)
                .map(|patch| DiffRow::around(patch, selection))
                .unwrap_or_default();
            if self.writes.add_annotation(context) {
                self.files_version += 1;
            }
        }
    }

    pub fn discard_review(&mut self) {
        if self.writes.discard_review() {
            self.files_version += 1;
        }
    }

    pub fn inline_review_annotations(&self) -> &[Annotation] {
        if self.file_actions_available()
            && self.writes.formal.revision.as_ref() == self.revision.as_ref()
        {
            &self.writes.formal.annotations
        } else {
            &[]
        }
    }

    pub fn remove_inline_annotation(&mut self, id: Uuid) {
        if let Some(annotation) = self
            .inline_review_annotations()
            .iter()
            .find(|row| row.id == id)
            && let Some(revision) = self.writes.formal.revision.as_ref()
            && self.line_is_current(&annotation.selection, revision)
        {
            self.remove_review_annotation(id);
        }
    }

    pub fn remove_review_annotation(&mut self, id: Uuid) {
        if self.writes.phase().is_none() {
            self.writes.formal.annotations.retain(|row| row.id != id);
            self.files_version += 1;
        }
    }

    pub fn revalidate_review_revision(&mut self) {
        self.refresh();
    }

    pub fn apply_review_receipt(&mut self, attempt: &Attempt, outcome: Confirmed) {
        self.writes.complete(attempt.id, &outcome);
        match (outcome, &attempt.action) {
            (Confirmed::Comment(comment), Action::Reply { thread, .. }) => {
                // Reads issued before the receipt cannot replace the confirmed reply.
                self.retire_review_thread_reads();
                for (resource, replies) in [
                    (Resource::Replies(thread.clone()), &mut self.replies),
                    (
                        Resource::FileReplies(thread.clone()),
                        &mut self.file_replies,
                    ),
                ] {
                    self.active.remove(&resource);
                    if let Some(list) = replies.get_mut(thread) {
                        list.fail();
                        if !list.rows.iter().any(|row| row.id == comment.id) {
                            list.rows.push(comment.clone());
                        }
                    }
                }
            }
            (Confirmed::Resolution(value), Action::Resolve { .. }) => {
                self.retire_review_thread_reads();
                for thread in self
                    .threads
                    .rows
                    .iter_mut()
                    .chain(&mut self.file_threads.rows)
                    .filter(|thread| thread.id == value.id)
                {
                    thread.is_resolved = value.is_resolved;
                    thread.viewer_can_resolve = value.viewer_can_resolve;
                    thread.viewer_can_unresolve = value.viewer_can_unresolve;
                }
            }
            (Confirmed::Review(review), Action::Review(submission)) => {
                self.active.remove(&Resource::Activity);
                self.activity.fail();
                if !self.activity.rows.iter().any(|row| row.id == review.id) {
                    self.activity.rows.push(review);
                }
                self.restart(Resource::Summary);
                if !submission.annotations.is_empty() {
                    self.reload_review_threads();
                }
            }
            (Confirmed::Comment(_), Action::Comment { .. }) => {
                self.activity.begin_refresh();
                self.restart(Resource::Activity);
            }
            (Confirmed::Comment(_), Action::Line { .. }) => {
                self.activity.begin_refresh();
                self.restart(Resource::Activity);
                self.reload_review_threads();
            }
            (Confirmed::Reaction(reactions), Action::React(_)) => self.apply_reactions(reactions),
            (Confirmed::Deleted, Action::Delete(deletion)) => self.remove_comment(deletion),
            (Confirmed::Lifecycle(status), Action::Lifecycle { .. }) => {
                self.apply_lifecycle(status)
            }
            (Confirmed::Merge(update), Action::Merge(_)) => self.apply_merge(update),
            (Confirmed::Task(text), Action::Task(edit)) => self.apply_task(edit, text),
            (Confirmed::Metadata(receipt), Action::Metadata(edit)) => {
                self.apply_metadata(edit, receipt)
            }
            _ => {}
        }
        self.conversation_version += 1;
        self.files_version += 1;
    }

    pub(super) fn retire_review_thread_reads(&mut self) {
        self.active.remove(&Resource::Threads);
        self.active.remove(&Resource::FileThreads);
        self.threads.fail();
        self.file_threads.fail();
    }

    fn reload_review_threads(&mut self) {
        self.refresh_file_threads = true;
        if self.section == Section::Files {
            self.load_file_threads();
            // Reload the Conversation copy when it next becomes active.
            self.threads.paging.loaded = false;
        } else {
            self.threads.begin_refresh();
            self.restart(Resource::Threads);
        }
    }
}
