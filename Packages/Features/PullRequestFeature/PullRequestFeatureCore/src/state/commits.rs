//! The commits of the pull request, and the diff of the one that is chosen. The diff of a commit
//! is a `State` of its own, so nothing of it mixes with the diff of the pull request.
use super::*;

/// GitHub lists at most 250 commits of a pull request, in pages of 100.
pub const COMMIT_LIMIT: usize = 250;
const COMMIT_PAGE: usize = 100;
/// GitHub gives the files of a commit in pages of 300, and at most 3,000 of them.
const FILE_PAGE: usize = 300;
const FILE_PAGES: usize = 10;

#[derive(Default)]
pub struct Commits {
    /// Newest first. Empty until the list is complete.
    pub rows: Vec<Commit>,
    pub loaded: bool,
    pages: Vec<Commit>,
    list: Option<Transfer>,
    pub choice: Option<Choice>,
}

pub struct Choice {
    pub sha: String,
    /// The diff of the commit. It has no files until `loaded`.
    pub diff: Box<State>,
    pub loaded: bool,
    files: Vec<CommitFile>,
    pages: usize,
    bytes: usize,
    transfer: Option<Transfer>,
}

impl Commits {
    /// Forgets the list, which belongs to a head commit, and unfinished reads. The diff of a
    /// commit does not change, so it stays.
    pub(super) fn reset(&mut self) {
        self.rows.clear();
        self.pages.clear();
        (self.loaded, self.list) = (false, None);
        if let Some(choice) = &mut self.choice
            && !choice.loaded
        {
            choice.restart();
        }
    }
}

impl Choice {
    fn new(sha: String, link: Link) -> Self {
        Self {
            sha,
            diff: Box::new(commit_diff(link, Vec::new(), false)),
            loaded: false,
            files: Vec::new(),
            pages: 0,
            bytes: 0,
            transfer: None,
        }
    }

    /// Forgets the parts of an unfinished read.
    fn restart(&mut self) {
        (self.pages, self.bytes, self.transfer) = (0, 0, None);
        self.files.clear();
    }
}

impl State {
    /// The diff that Files changed shows: of one commit, else of the pull request.
    pub fn shown(&self) -> &State {
        let choice = self.commits.choice.as_ref();
        choice.map_or(self, |choice| &choice.diff)
    }

    pub fn shown_mut(&mut self) -> &mut State {
        match self.commits.choice {
            Some(ref mut choice) => &mut choice.diff,
            None => self,
        }
    }

    /// Chooses one commit, or all of them.
    pub fn choose_commit(&mut self, sha: Option<&str>) {
        if self
            .commits
            .choice
            .as_ref()
            .map(|choice| choice.sha.as_str())
            == sha
        {
            return;
        }
        // A late reply of the earlier choice finds no read.
        self.active.remove(&Resource::CommitFiles);
        self.errors.remove(&Resource::CommitFiles);
        self.commits.choice = sha.map(|sha| Choice::new(sha.into(), self.link.clone()));
        self.load_commit();
    }

    /// Reads the list of commits, or continues. A failed read starts again.
    pub fn load_commits(&mut self) {
        if self.commits.loaded || self.loading(&Resource::Commits) {
            return;
        }
        if self.errors.contains_key(&Resource::Commits) {
            (self.commits.list, self.commits.pages) = (None, Vec::new());
        }
        let page = self.commits.pages.len() / COMMIT_PAGE + 1;
        let transfer = self.commits.list.take();
        self.commits.list = self.read_commit_page(Resource::Commits, String::new(), page, transfer);
    }

    /// Reads the chosen commit, or continues.
    pub fn load_commit(&mut self) {
        if self.loading(&Resource::CommitFiles) {
            return;
        }
        let Some(choice) = &mut self.commits.choice else {
            return;
        };
        if choice.loaded {
            return;
        }
        if self.errors.contains_key(&Resource::CommitFiles) {
            choice.restart();
        }
        let (sha, page, transfer) = (choice.sha.clone(), choice.pages + 1, choice.transfer.take());
        let transfer = self.read_commit_page(Resource::CommitFiles, sha, page, transfer);
        if let Some(choice) = &mut self.commits.choice {
            choice.transfer = transfer;
        }
    }

    fn read_commit_page(
        &mut self,
        resource: Resource,
        sha: String,
        number: usize,
        transfer: Option<Transfer>,
    ) -> Option<Transfer> {
        // A transfer can pause when another section takes over.
        let revision = self
            .revision
            .clone()
            .filter(|_| self.section == Section::Files);
        let Some(revision) = revision else {
            return transfer;
        };
        let transfer = transfer.unwrap_or_else(|| {
            Transfer::new(PatchPage {
                id: Uuid::new_v4(),
                number,
                revision,
                commit: Some(sha),
            })
        });
        let (page, offset) = (transfer.page.clone(), transfer.bytes.len());
        self.enqueue(resource, None, Some(page), offset);
        Some(transfer)
    }

    pub(super) fn accept_commit_chunk(
        &mut self,
        read: &Read,
        chunk: PatchChunk,
    ) -> Result<(), &'static str> {
        let transfer = match &read.resource {
            Resource::Commits => &mut self.commits.list,
            _ => match &mut self.commits.choice {
                Some(choice) => &mut choice.transfer,
                None => return Ok(()),
            },
        };
        let Some(transfer) = transfer else {
            return Ok(());
        };
        if let Some(next) = transfer.add(read, chunk, self.revision.as_ref())? {
            let page = transfer.page.clone();
            if self.section == Section::Files {
                self.enqueue(read.resource.clone(), None, Some(page), next);
            }
            return Ok(());
        }
        if read.resource == Resource::Commits {
            self.accept_commit_list()
        } else {
            self.accept_commit_files()
        }
    }

    fn accept_commit_list(&mut self) -> Result<(), &'static str> {
        let Some(transfer) = self.commits.list.take() else {
            return Ok(());
        };
        let rows: Vec<Commit> = serde_json::from_slice(&transfer.bytes)
            .map_err(|_| "The commits could not be decoded.")?;
        let count = rows.len();
        self.commits.pages.extend(rows);
        if count == COMMIT_PAGE && self.commits.pages.len() < COMMIT_LIMIT {
            self.load_commits();
            return Ok(());
        }
        // GitHub lists the oldest first.
        self.commits.rows = std::mem::take(&mut self.commits.pages);
        self.commits.rows.reverse();
        self.commits.loaded = true;
        // A force push can take the chosen commit away.
        let gone = self.commits.choice.as_ref().is_some_and(|choice| {
            self.commits.rows.len() < COMMIT_LIMIT
                && !self.commits.rows.iter().any(|row| row.sha == choice.sha)
        });
        if gone {
            self.choose_commit(None);
        }
        Ok(())
    }

    fn accept_commit_files(&mut self) -> Result<(), &'static str> {
        let Some(choice) = &mut self.commits.choice else {
            return Ok(());
        };
        let Some(transfer) = choice.transfer.take() else {
            return Ok(());
        };
        choice.bytes += transfer.bytes.len();
        if choice.bytes > PATCH_LIMIT {
            return Err("The diffs of this commit reached their memory limit.");
        }
        let files: Vec<CommitFile> = serde_json::from_slice(&transfer.bytes)
            .map_err(|_| "The commit could not be decoded.")?;
        let count = files.len();
        choice.files.extend(files);
        choice.pages += 1;
        if count == FILE_PAGE && choice.pages < FILE_PAGES {
            self.load_commit();
            return Ok(());
        }
        let files = std::mem::take(&mut choice.files);
        *choice.diff = commit_diff(self.link.clone(), files, true);
        choice.loaded = true;
        Ok(())
    }
}

/// A diff with no revision and no summary, so that it offers no write and reads nothing.
fn commit_diff(mut link: Link, files: Vec<CommitFile>, loaded: bool) -> State {
    (link.section, link.anchor) = (Section::Files, None);
    let mut state = State::new(link);
    state.order.clear();
    state.active.clear();
    for file in files {
        state.files.rows.push(File {
            path: file.patch.filename.clone(),
            additions: file.additions,
            deletions: file.deletions,
            change_type: file.status.to_uppercase(),
            viewer_viewed_state: "UNVIEWED".into(),
        });
        state.patches.push(file.patch);
    }
    state.files.paging.loaded = loaded;
    state.file_data_epoch = u64::from(loaded);
    state.changed_files = state.files.rows.len();
    state.selected = state.files.rows.first().map(|file| FileFocus {
        path: file.path.clone(),
        lines: None,
    });
    state
}
