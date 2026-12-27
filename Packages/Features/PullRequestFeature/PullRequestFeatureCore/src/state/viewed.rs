use super::*;
use serde::Serialize;

#[derive(Clone)]
pub struct ViewedAttempt {
    pub id: Uuid,
    pub path: String,
    pub desired: bool,
    pub revision: Revision,
    pub after: Option<String>,
}

pub enum ViewedRequest {
    Write(ViewedAttempt),
    Check(ViewedAttempt),
}

#[derive(Default)]
pub(super) struct ViewedFiles {
    cursors: BTreeMap<String, Option<String>>,
    replacement: BTreeMap<String, Option<String>>,
    changes: BTreeMap<String, ViewedChange>,
    confirmed_during_refresh: BTreeMap<String, bool>,
}

enum ViewedChange {
    Pending(ViewedAttempt),
    Retry(ViewedAttempt),
    Settled(Option<String>),
    NeedsApproval(String),
}

#[derive(Serialize)]
pub struct ViewedStatus<'a> {
    pending: bool,
    retry: bool,
    viewed: bool,
    error: Option<&'a str>,
}

#[derive(Debug, PartialEq)]
pub struct ViewedError<'a> {
    pub file: &'a str,
    pub message: &'a str,
    /// The organization must approve the OAuth app before a retry can succeed.
    pub needs_approval: bool,
}

impl ViewedFiles {
    pub(super) fn finish_refresh(&mut self, files: &mut [File]) {
        let confirmations = std::mem::take(&mut self.confirmed_during_refresh);
        for file in files {
            if let Some(viewed) = confirmations.get(&file.path) {
                file.viewer_viewed_state = viewed_value(*viewed);
            }
        }
    }

    pub(super) fn fail_refresh(&mut self) {
        self.confirmed_during_refresh.clear();
    }

    pub(super) fn accept_page(
        &mut self,
        first: bool,
        after: Option<String>,
        paths: Vec<String>,
        replacing: bool,
        finished: bool,
    ) {
        let map = if replacing {
            &mut self.replacement
        } else {
            &mut self.cursors
        };
        if first {
            map.clear();
        }
        for path in paths {
            map.entry(path).or_insert_with(|| after.clone());
        }
        if replacing && finished {
            self.cursors = std::mem::take(&mut self.replacement);
            self.changes.retain(|path, change| {
                self.cursors.contains_key(path) && !matches!(change, ViewedChange::Settled(None))
            });
        }
    }
}

fn viewed_value(viewed: bool) -> String {
    if viewed { "VIEWED" } else { "UNVIEWED" }.into()
}

impl ViewedChange {
    fn error(&self) -> Option<&str> {
        match self {
            Self::Pending(_) => None,
            Self::Retry(_) => Some("GitHub did not confirm the change. Check viewed status again."),
            Self::Settled(error) => error.as_deref(),
            Self::NeedsApproval(error) => Some(error),
        }
    }
}

impl State {
    pub fn file_actions_available(&self) -> bool {
        self.section == Section::Files
            && self
                .revision
                .as_ref()
                .is_some_and(|revision| self.has_current_file_revision(revision))
    }

    pub fn file_viewed_available(&self) -> bool {
        self.section == Section::Files
            && self.files.refresh.is_none()
            && self
                .revision
                .as_ref()
                .is_some_and(|revision| self.has_viewed_catalog(revision))
    }

    fn has_viewed_catalog(&self, revision: &Revision) -> bool {
        self.revision.as_ref() == Some(revision)
            && !revision.id.is_empty()
            && !revision.base_ref_oid.is_empty()
            && !revision.head_ref_oid.is_empty()
            && !self.files.rows.is_empty()
    }

    pub fn file_viewed_error(&self) -> Option<ViewedError<'_>> {
        self.viewed_files.changes.iter().find_map(|(path, change)| {
            Some(ViewedError {
                file: path.rsplit('/').next().unwrap_or(path),
                message: change.error()?,
                needs_approval: matches!(change, ViewedChange::NeedsApproval(_)),
            })
        })
    }

    pub fn viewed_statuses(&self) -> BTreeMap<&str, ViewedStatus<'_>> {
        self.files
            .rows
            .iter()
            .filter_map(|file| {
                let change = self.viewed_files.changes.get(&file.path)?;
                Some((
                    file.path.as_str(),
                    ViewedStatus {
                        pending: matches!(change, ViewedChange::Pending(_)),
                        retry: matches!(change, ViewedChange::Retry(_)),
                        viewed: file.viewer_viewed_state == "VIEWED",
                        error: change.error(),
                    },
                ))
            })
            .collect()
    }

    pub fn begin_file_viewed(&mut self, path: &str) -> Option<ViewedRequest> {
        let revision = self.revision.clone()?;
        // Viewed is scoped to the issued catalog. The backend checks that file
        // and revision again before writing, independently of Summary.
        if !self.file_viewed_available() {
            return None;
        }
        let after = self.viewed_files.cursors.get(path)?.clone();
        let request = match self.viewed_files.changes.get(path) {
            Some(ViewedChange::Pending(_)) => return None,
            Some(ViewedChange::Retry(attempt)) => ViewedRequest::Check(ViewedAttempt {
                id: Uuid::new_v4(),
                after,
                ..attempt.clone()
            }),
            _ => {
                let viewed = self
                    .files
                    .rows
                    .iter()
                    .find(|file| file.path == path)?
                    .viewer_viewed_state
                    == "VIEWED";
                ViewedRequest::Write(ViewedAttempt {
                    id: Uuid::new_v4(),
                    path: path.into(),
                    desired: !viewed,
                    revision,
                    after,
                })
            }
        };
        let attempt = match &request {
            ViewedRequest::Write(attempt) | ViewedRequest::Check(attempt) => attempt,
        };
        self.viewed_files
            .changes
            .insert(path.into(), ViewedChange::Pending(attempt.clone()));
        self.files_version += 1;
        Some(request)
    }

    pub fn reject_file_viewed(&mut self, attempt: &ViewedAttempt, error: String, stale: bool) {
        if self.is_pending_viewed(attempt) {
            self.set_viewed_change(attempt, ViewedChange::Settled(Some(error)));
            if stale {
                self.refresh();
            }
        }
    }

    /// Records that the organization owning this repository has not approved the OAuth app.
    pub fn require_viewed_approval(&mut self, attempt: &ViewedAttempt) {
        if self.is_pending_viewed(attempt) {
            let message = format!(
                "The {} organization hasn’t approved GHOrchestrator. An organization owner must approve it.",
                self.link.address.repository.owner()
            );
            self.set_viewed_change(attempt, ViewedChange::NeedsApproval(message));
        }
    }

    pub fn finish_file_viewed(&mut self, attempt: &ViewedAttempt, status: Option<bool>) {
        if !self.is_pending_viewed(attempt) {
            return;
        }
        let Some(viewed) = status.filter(|_| self.has_viewed_catalog(&attempt.revision)) else {
            self.set_viewed_change(attempt, ViewedChange::Retry(attempt.clone()));
            return;
        };
        let path = &attempt.path;
        let Some(file) = self.files.rows.iter_mut().find(|file| file.path == *path) else {
            self.viewed_files.changes.remove(path);
            return;
        };
        if viewed == attempt.desired {
            file.viewer_viewed_state = viewed_value(viewed);
            if self.files.refresh.is_some() {
                // Replacement pages may have been fetched before the write completed.
                self.viewed_files
                    .confirmed_during_refresh
                    .insert(path.clone(), viewed);
            }
            if viewed {
                self.expanded.remove(path);
                self.collapsed.insert(path.clone());
            } else {
                self.collapsed.remove(path);
                self.expanded.insert(path.clone());
                if !self.patches.iter().any(|patch| patch.filename == *path) {
                    self.focus_file(path.clone());
                }
            }
        }
        let error = (viewed != attempt.desired)
            .then(|| "GitHub still shows the previous viewed status. Try again.".into());
        self.set_viewed_change(attempt, ViewedChange::Settled(error));
    }

    fn is_pending_viewed(&self, attempt: &ViewedAttempt) -> bool {
        matches!(self.viewed_files.changes.get(&attempt.path),
            Some(ViewedChange::Pending(pending)) if pending.id == attempt.id)
    }

    fn set_viewed_change(&mut self, attempt: &ViewedAttempt, change: ViewedChange) {
        self.viewed_files
            .changes
            .insert(attempt.path.clone(), change);
        self.files_version += 1;
    }
}
