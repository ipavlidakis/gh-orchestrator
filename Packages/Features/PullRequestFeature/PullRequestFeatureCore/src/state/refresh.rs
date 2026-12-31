//! Reloads the pull request without discarding drafts, choices or open sheets.
use super::*;

impl State {
    pub fn refresh_checks(&mut self) {
        match &self.checks_recovery {
            ChecksRecovery::AwaitingSummary(_) => return,
            ChecksRecovery::NeedsSummary(mismatch) => {
                self.checks_recovery = ChecksRecovery::AwaitingSummary(mismatch.clone());
                self.active.remove(&Resource::Checks);
                self.errors.remove(&Resource::Checks);
                self.queue(Resource::Summary, None);
            }
            ChecksRecovery::Current => self.restart(Resource::Checks),
        }
        self.checks.details = None;
        self.checks.rows.begin_refresh();
    }

    /// Reloads the summary and the current section.
    pub fn refresh(&mut self) {
        self.restart(Resource::Summary);
        if self.section != Section::Files {
            self.refresh_checks();
        }
        match self.section {
            Section::Conversation => {
                self.refresh_activity();
                self.refresh_threads();
            }
            Section::Comments => self.refresh_threads(),
            Section::Checks | Section::Merge => {}
            Section::Files => self.refresh_files(),
        }
    }

    /// Reloads the current section and every other section that already has data.
    /// Does nothing while an earlier call still runs.
    pub fn refresh_window(&mut self) {
        if self.refreshing() {
            return;
        }
        // An error left over from an earlier read must not look like a failure of this one.
        self.errors
            .retain(|resource, _| matches!(resource, Resource::Choices(..)));
        self.refresh();
        let section = self.section;
        if section == Section::Files && self.checks.rows.paging.loaded {
            self.refresh_checks();
        }
        if section != Section::Conversation && self.activity.paging.loaded {
            self.refresh_activity();
        }
        if !matches!(section, Section::Conversation | Section::Comments)
            && self.threads.paging.loaded
        {
            self.refresh_threads();
        }
        if section != Section::Files && self.files.paging.loaded {
            self.refresh_files();
        }
        self.refreshing = true;
    }

    /// Whether the reads of `refresh_window` still run. The choices of an open
    /// picker load on their own.
    pub fn refreshing(&self) -> bool {
        self.refreshing
            && self
                .active
                .keys()
                .any(|resource| !matches!(resource, Resource::Choices(..)))
    }

    /// Whether a read of the last `refresh_window` failed. The earlier data stays.
    pub fn refresh_failed(&self) -> bool {
        self.errors
            .keys()
            .any(|resource| !matches!(resource, Resource::Choices(..)))
    }

    pub(super) fn settle_refresh(&mut self) {
        self.refreshing = self.refreshing();
    }

    pub(super) fn refresh_activity(&mut self) {
        self.activity_stale = false;
        self.activity.begin_refresh();
        self.restart(Resource::Activity);
        self.restart(Resource::ReviewRequests);
        self.restart(Resource::ProjectItems);
    }

    fn refresh_threads(&mut self) {
        self.threads.begin_refresh();
        self.restart(Resource::Threads);
        let ids: Vec<_> = self
            .replies
            .iter()
            .filter(|(_, list)| list.count > 1)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(list) = self.replies.get_mut(&id) {
                list.begin_refresh();
            }
            self.restart(Resource::Replies(id));
        }
    }

    fn refresh_files(&mut self) {
        // A push can add commits. The list is read again when it is used.
        self.active.remove(&Resource::Commits);
        self.active.remove(&Resource::CommitFiles);
        self.errors.remove(&Resource::Commits);
        self.errors.remove(&Resource::CommitFiles);
        self.commits.reset();
        self.files.begin_refresh();
        self.refresh_file_threads = true;
        self.active.retain(|resource, _| {
            !matches!(resource, Resource::FileThreads | Resource::FileReplies(_))
        });
        self.patch_refresh_pages = self.patch_pages;
        self.patch_replacement.clear();
        self.replacement_bytes = 0;
        self.patch_pages = 0;
        self.patch_finished = false;
        self.patch_transfer = None;
        self.active.remove(&Resource::Patch);
        self.errors.remove(&Resource::Patch);
        if self.files.paging.loaded || !self.loading(&Resource::Files) {
            self.restart(Resource::Files);
        }
    }
}
