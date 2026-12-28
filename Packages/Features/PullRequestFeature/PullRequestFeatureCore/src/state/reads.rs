use super::*;
use serde::de::DeserializeOwned;

impl State {
    pub(super) fn load_file_details(&mut self) {
        if self.section != Section::Files {
            return;
        }
        if self.selected.is_none()
            && self.pending.is_none()
            && let Some(file) = self.files.rows.first()
        {
            self.selected = Some(FileFocus {
                path: file.path.clone(),
                lines: None,
            });
        }
        self.load_file_threads();
        self.load_selected_patch();
    }

    pub(super) fn load_file_threads(&mut self) {
        if self.section != Section::Files || self.revision.is_none() || self.files.refresh.is_some()
        {
            return;
        }
        if std::mem::take(&mut self.refresh_file_threads) {
            self.file_threads.begin_refresh();
            self.restart(Resource::FileThreads);
            let paged: Vec<_> = self
                .file_replies
                .iter_mut()
                .filter_map(|(id, list)| {
                    if list.count <= 1 {
                        return None;
                    }
                    list.begin_refresh();
                    Some(id.clone())
                })
                .collect();
            for id in paged {
                self.restart(Resource::FileReplies(id));
            }
        } else if !self.file_threads.paging.loaded {
            self.queue(Resource::FileThreads, None);
        }
    }

    pub fn loading(&self, resource: &Resource) -> bool {
        self.active.contains_key(resource)
            || (*resource == Resource::Checks
                && matches!(self.checks_recovery, ChecksRecovery::AwaitingSummary(_)))
    }

    pub fn next(&mut self, resource: Resource) {
        let paging = match &resource {
            Resource::Activity => &self.activity.paging,
            Resource::Threads => &self.threads.paging,
            Resource::FileThreads if self.revision.is_some() && self.files.refresh.is_none() => {
                &self.file_threads.paging
            }
            Resource::Replies(id) | Resource::FileReplies(id) => {
                let replies = if matches!(resource, Resource::FileReplies(_)) {
                    if self.files.refresh.is_some() || self.revision.is_none() {
                        return;
                    }
                    &self.file_replies
                } else {
                    &self.replies
                };
                let Some(list) = replies.get(id) else {
                    return;
                };
                &list.paging
            }
            Resource::Checks if self.checks_recovery == ChecksRecovery::Current => {
                &self.checks.rows.paging
            }
            Resource::Files => &self.files.paging,
            _ => return,
        };
        let next = paging.next.clone();
        if resource == Resource::Files && self.files.count >= CATALOG_LIMIT {
            self.errors.insert(
                resource,
                "GitHub limits the available file catalog to 3,000 files.".into(),
            );
        } else if !paging.loaded || next.is_some() {
            self.queue(resource, next);
        } else if self.errors.contains_key(&resource) {
            // A failed refresh can leave a complete older page with no next cursor.
            match resource {
                Resource::Activity => self.activity.begin_refresh(),
                Resource::Threads => self.threads.begin_refresh(),
                _ => return,
            }
            self.queue(resource, None);
        }
    }

    pub fn drain(&mut self) -> Vec<Read> {
        std::mem::take(&mut self.order)
            .into_iter()
            .filter(|read| self.active.get(&read.resource) == Some(&read.ticket))
            .collect()
    }

    pub(super) fn restart(&mut self, resource: Resource) {
        self.active.remove(&resource);
        self.queue(resource, None);
    }

    pub(super) fn queue(&mut self, resource: Resource, after: Option<String>) {
        self.enqueue(resource, after, None, 0);
    }

    pub(super) fn enqueue(
        &mut self,
        resource: Resource,
        after: Option<String>,
        patch: Option<PatchPage>,
        offset: usize,
    ) {
        if self.loading(&resource) {
            return;
        }
        self.serial += 1;
        self.errors.remove(&resource);
        if matches!(resource, Resource::FileReplies(_)) {
            self.files_version += 1;
        }
        self.active.insert(resource.clone(), self.serial);
        self.order.push(Read {
            resource,
            ticket: self.serial,
            after,
            file_document: self.file_document,
            patch,
            offset,
        });
    }

    pub fn complete(&mut self, read: Read, result: Result<Value, BackendFailure>) {
        if self.active.get(&read.resource) != Some(&read.ticket) {
            return;
        }
        self.active.remove(&read.resource);
        if read.resource == Resource::Files && read.file_document != self.file_document {
            // Let the old catalog page settle before starting another on this binding.
            self.queue(Resource::Files, None);
            return;
        }
        let first = read.after.is_none();
        let result = result
            .map_err(|error| error_text(&read.resource, &error))
            .and_then(|value| self.accept(&read, first, value).map_err(str::to_owned));
        if let (Resource::Summary, ChecksRecovery::AwaitingSummary(mismatch), Err(error)) =
            (&read.resource, &self.checks_recovery, &result)
        {
            self.checks_recovery = ChecksRecovery::NeedsSummary(mismatch.clone());
            self.checks.rows.fail();
            self.errors.insert(Resource::Checks, error.clone());
        }
        match result {
            Ok(Some(next)) => self.queue(read.resource, Some(next)),
            Ok(None) => {}
            Err(error) => {
                match &read.resource {
                    Resource::Activity => self.activity.fail(),
                    Resource::Threads => self.threads.fail(),
                    Resource::FileThreads => self.file_threads.fail(),
                    Resource::FileReplies(id) => {
                        if let Some(list) = self.file_replies.get_mut(id) {
                            list.fail();
                        }
                        self.files_version += 1;
                    }
                    Resource::Replies(id) => {
                        if let Some(list) = self.replies.get_mut(id) {
                            list.fail();
                        }
                    }
                    Resource::Checks => self.checks.rows.fail(),
                    Resource::Files => {
                        self.files.fail();
                        self.viewed_files.fail_refresh();
                    }
                    Resource::Patch => {
                        self.patch_transfer = None;
                    }
                    Resource::Summary
                    | Resource::ReviewRequests
                    | Resource::ProjectItems
                    | Resource::Choices(..) => {}
                }
                self.errors.insert(read.resource, error);
            }
        }
        self.settle_refresh();
    }

    fn accept(
        &mut self,
        read: &Read,
        first: bool,
        value: Value,
    ) -> Result<Option<String>, &'static str> {
        match &read.resource {
            Resource::Summary => {
                let summary: Summary = decode(value)?;
                let awaiting = matches!(self.checks_recovery, ChecksRecovery::AwaitingSummary(_));
                let reconciled = match &self.checks_recovery {
                    ChecksRecovery::Current => false,
                    ChecksRecovery::NeedsSummary(mismatch)
                    | ChecksRecovery::AwaitingSummary(mismatch) => {
                        let compatible = summary.head_ref_oid.as_ref().is_some_and(|head| {
                            // A new Summary request can confirm the cached head. A joined
                            // request predating the mismatch must show a different head.
                            head != &mismatch.summary_head
                                || read.ticket > mismatch.last_issued_ticket
                        });
                        if !compatible && awaiting {
                            return Err(
                                "The current head commit is unavailable. Refresh checks to try again.",
                            );
                        }
                        compatible
                    }
                };
                if reconciled {
                    self.checks_recovery = ChecksRecovery::Current;
                }
                let mut checks_changed = false;
                let revision = summary.revision().filter(|revision| {
                    !revision.id.is_empty()
                        && !revision.base_ref_oid.is_empty()
                        && !revision.head_ref_oid.is_empty()
                });
                if let Some(revision) = revision.as_ref() {
                    let previous = self.summary.as_ref().and_then(Summary::revision);
                    if previous.as_ref() != Some(revision)
                        && self
                            .revision
                            .as_ref()
                            .or(previous.as_ref())
                            .is_some_and(|current| current != revision)
                    {
                        self.reset_files();
                    }
                    if self.checks.head.is_some() && self.checks.head != summary.head_ref_oid {
                        self.checks = CheckSlot::new();
                        self.active.remove(&Resource::Checks);
                        checks_changed = true;
                    }
                }
                self.summary = Some(summary);
                if revision.is_some()
                    && !self.files.paging.loaded
                    && !self.errors.contains_key(&Resource::Files)
                {
                    self.queue(Resource::Files, None);
                }
                if (reconciled || checks_changed) && (awaiting || self.section != Section::Files) {
                    self.restart(Resource::Checks);
                }
                self.conversation_version += 1;
            }
            Resource::Activity => {
                self.conversation_version += 1;
                let page = decode(value).map_err(|_| "Pull request activity could not be read.")?;
                let next = self
                    .activity
                    .accept(page, first, PAGE_LIMIT, |row| row.id.clone())?;
                return Ok(next.or_else(|| self.activity.eager_next()));
            }
            Resource::Threads | Resource::FileThreads => {
                let (threads, replies, version) = if read.resource == Resource::FileThreads {
                    (
                        &mut self.file_threads,
                        &mut self.file_replies,
                        &mut self.files_version,
                    )
                } else {
                    (
                        &mut self.threads,
                        &mut self.replies,
                        &mut self.conversation_version,
                    )
                };
                let replacement = first || threads.refresh.is_some();
                let page = decode(value).map_err(|_| "Review threads could not be read.")?;
                let next = threads.accept(page, first, PAGE_LIMIT, |row| row.id.clone())?;
                if next.is_none() {
                    let current: BTreeSet<_> =
                        threads.rows.iter().map(|thread| &thread.id).collect();
                    replies.retain(|id, _| current.contains(id));
                    for thread in &threads.rows {
                        let list = replies.entry(thread.id.clone()).or_default();
                        if !list.paging.loaded || (replacement && list.count <= 1) {
                            list.accept(thread.comments.clone(), true, PAGE_LIMIT, |row| {
                                row.id.clone()
                            })?;
                        }
                    }
                    *version += 1;
                    if read.resource == Resource::Threads {
                        return Ok(threads.eager_next());
                    }
                }
                return Ok(next);
            }
            Resource::Replies(id) | Resource::FileReplies(id) => {
                let (replies, version) = if matches!(read.resource, Resource::FileReplies(_)) {
                    (&mut self.file_replies, &mut self.files_version)
                } else {
                    (&mut self.replies, &mut self.conversation_version)
                };
                if let Some(list) = replies.get_mut(id) {
                    let more =
                        list.accept(decode(value)?, first, PAGE_LIMIT, |row| row.id.clone())?;
                    if more.is_none() {
                        // A locally acknowledged reply may be newer than the next page.
                        list.rows.sort_by(|first, second| {
                            first.created_at.total_cmp(&second.created_at)
                        });
                        *version += 1;
                    }
                    return Ok(more);
                }
            }
            Resource::ReviewRequests | Resource::ProjectItems | Resource::Choices(..) => {
                self.accept_metadata(read, first, value)?;
            }
            Resource::Checks => {
                let page: ChecksPage = decode(value)?;
                if let Some((summary, _)) = self
                    .summary
                    .as_ref()
                    .and_then(|summary| summary.head_ref_oid.as_ref())
                    .zip(page.head_ref_oid.as_ref())
                    .filter(|(summary, checks)| summary != checks)
                {
                    self.checks_recovery = ChecksRecovery::NeedsSummary(ChecksMismatch {
                        summary_head: summary.clone(),
                        last_issued_ticket: self.serial,
                    });
                    return Err("The head commit changed. Refresh checks to load its results.");
                }
                if self.checks.rows.paging.loaded && self.checks.head != page.head_ref_oid {
                    self.checks = CheckSlot::new();
                    if !first {
                        self.queue(Resource::Checks, None);
                        return Ok(None);
                    }
                }
                let more = self
                    .checks
                    .rows
                    .accept(page.checks, first, PAGE_LIMIT, |row| {
                        row.id.clone().unwrap_or_else(|| {
                            format!("{}:{}", row.name, row.details_url.as_deref().unwrap_or(""))
                        })
                    })?;
                self.checks.head = page.head_ref_oid;
                self.checks_recovery = ChecksRecovery::Current;
                self.checks.rollup_state = page.rollup_state;
                if self.checks.actions_reference != page.actions_reference {
                    self.checks.details = None;
                }
                self.checks.actions_reference = page.actions_reference;
                return Ok(more);
            }
            Resource::Files => {
                let page: Catalog = decode(value)?;
                if self
                    .revision
                    .as_ref()
                    .is_some_and(|previous| *previous != page.revision)
                {
                    self.reset_files();
                    if !first {
                        self.queue(Resource::Files, None);
                        return Ok(None);
                    }
                }
                self.revision = Some(page.revision);
                self.changed_files = page.changed_files;
                let refreshing = self.files.refresh.is_some();
                let replacement = first || refreshing;
                let paths = page
                    .files
                    .nodes
                    .iter()
                    .map(|file| file.path.clone())
                    .collect();
                let next = self
                    .files
                    .accept(page.files, first, CATALOG_LIMIT, |row| row.path.clone())?;
                self.viewed_files.accept_page(
                    first,
                    read.after.clone(),
                    paths,
                    refreshing,
                    next.is_none(),
                );
                if next.is_none() {
                    if refreshing {
                        self.viewed_files.finish_refresh(&mut self.files.rows);
                    }
                    if replacement {
                        self.file_data_epoch += 1;
                        self.file_digests.retain(|path, _| {
                            self.files.rows.iter().any(|file| &file.path == path)
                        });
                    }
                    if self.selected.as_ref().is_some_and(|selected| {
                        !self
                            .files
                            .rows
                            .iter()
                            .any(|file| file.path == selected.path)
                    }) {
                        self.selected = None;
                    }
                    self.files_version += 1;
                    self.load_file_details();
                }
                return Ok(next);
            }
            Resource::Patch => self.accept_patch(read, decode(value)?)?,
        }
        Ok(None)
    }

    pub(super) fn reset_files(&mut self) {
        self.files = List::default();
        self.viewed_files = viewed::ViewedFiles::default();
        self.file_threads = List::default();
        self.file_replies.clear();
        self.refresh_file_threads = false;
        self.active.retain(|resource, _| {
            !matches!(
                resource,
                Resource::Patch | Resource::FileThreads | Resource::FileReplies(_)
            )
        });
        self.errors.retain(|resource, _| {
            !matches!(
                resource,
                Resource::Files
                    | Resource::Patch
                    | Resource::FileThreads
                    | Resource::FileReplies(_)
            )
        });
        self.patch_transfer = None;
        self.patches.clear();
        self.patch_pages = 0;
        self.patch_bytes = 0;
        self.patch_finished = false;
        self.patch_refresh_pages = 0;
        self.patch_replacement.clear();
        self.replacement_bytes = 0;
        self.collapsed.clear();
        self.expanded.clear();
        self.file_digests.clear();
        self.selected = None;
        self.file_document += 1;
        self.files_version += 1;
        self.revision = None;
    }
}

pub(super) fn decode<T: DeserializeOwned>(value: Value) -> Result<T, &'static str> {
    serde_json::from_value(value).map_err(|_| "The pull request response could not be read.")
}

fn error_text(resource: &Resource, error: &BackendFailure) -> String {
    match error {
        BackendFailure::AuthenticationRequired => {
            "Connect GitHub CLI in Settings → GitHub to load the pull request.".into()
        }
        BackendFailure::AccessDenied => "GitHub denied access to this pull request.".into(),
        BackendFailure::StaleReference => {
            "The pull request changed. Press Command-R to load its current revision.".into()
        }
        BackendFailure::RateLimited { .. } => {
            "GitHub rate limited this request. Wait, then press Command-R.".into()
        }
        BackendFailure::Request { message, .. } if *resource == Resource::Patch => {
            format!("The diff could not be loaded. {message}")
        }
        BackendFailure::Request { message, .. } => message.clone(),
        _ if *resource == Resource::Patch => "The diff could not be loaded.".into(),
        _ if *resource == Resource::FileThreads => {
            "File review threads could not be loaded.".into()
        }
        _ if *resource == Resource::Files => "The changed files could not be loaded.".into(),
        _ => "The pull request read did not finish. Press Command-R to try again.".into(),
    }
}
