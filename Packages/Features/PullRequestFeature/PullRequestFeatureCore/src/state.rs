mod changes;
mod comments;
mod fields;
mod links;
mod merge;
mod patch;
mod picker;
mod reads;
mod review;
mod viewed;

pub use comments::{CommentFilter, CommentOptions, ThreadRow};
pub use merge::MergeStatus;
pub use picker::status_color;
pub use viewed::{ViewedAttempt, ViewedError, ViewedRequest};

use super::wire::*;
use gh_models::dashboard::BackendFailure;
use gh_presentation::{Anchor, Lines, Link, Paging, Section};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const PAGE_LIMIT: usize = 80;
/// The conversation lists the newest event first, but GitHub pages from the oldest.
// ponytail: 500 events load at once. Page backward if longer histories matter.
const EAGER_PAGES: usize = 10;
const CATALOG_LIMIT: usize = 30;
const TRANSFER_LIMIT: usize = 32 * 1024 * 1024;
const PATCH_LIMIT: usize = 16 * 1024 * 1024;
const ANCHOR_REPLY_LIMIT: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resource {
    Summary,
    Activity,
    Threads,
    Replies(String),
    /// The review requests with team details.
    ReviewRequests,
    ProjectItems,
    /// The picker choices that match the search text.
    Choices(super::picker::Source, String),
    FileThreads,
    FileReplies(String),
    Checks,
    Files,
    Patch,
}

#[derive(Clone, Debug)]
pub struct Read {
    pub resource: Resource,
    pub ticket: u64,
    pub after: Option<String>,
    file_document: u64,
    pub patch: Option<PatchPage>,
    pub offset: usize,
}

impl Read {
    pub fn operation(&self) -> (&'static str, Value) {
        let cursor = self
            .after
            .as_ref()
            .map_or_else(|| json!({}), |after| json!({"after":after}));
        match &self.resource {
            Resource::Summary => ("summary", json!({})),
            Resource::Activity => ("activity", cursor),
            Resource::Threads | Resource::FileThreads => ("threads", cursor),
            Resource::Replies(id) | Resource::FileReplies(id) => {
                let mut fields = cursor;
                fields["threadID"] = json!(id);
                ("replies", fields)
            }
            Resource::ReviewRequests | Resource::ProjectItems | Resource::Choices(..) => {
                self.metadata_operation()
            }
            Resource::Checks => ("checks", cursor),
            Resource::Files => ("files", cursor),
            Resource::Patch => ("patchPage", json!({"_0":self.patch,"offset":self.offset})),
        }
    }
}

pub struct List<T> {
    pub rows: Vec<T>,
    pub paging: Paging,
    count: usize,
    refresh: Option<Refresh<T>>,
}

struct Refresh<T> {
    rows: Vec<T>,
    paging: Paging,
    count: usize,
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            paging: Paging::default(),
            count: 0,
            refresh: None,
        }
    }
}

impl<T> List<T> {
    fn begin_refresh(&mut self) {
        self.refresh = Some(Refresh {
            rows: Vec::new(),
            paging: Paging::default(),
            count: 0,
        });
    }

    fn fail(&mut self) {
        self.refresh = None;
    }

    /// The next page to read without waiting for the viewer.
    fn eager_next(&self) -> Option<String> {
        self.paging
            .next
            .clone()
            .filter(|_| self.count < EAGER_PAGES)
    }

    fn accept(
        &mut self,
        page: Page<T>,
        first: bool,
        limit: usize,
        key: impl Fn(&T) -> String,
    ) -> Result<Option<String>, &'static str> {
        fn add<T>(rows: &mut Vec<T>, nodes: Vec<T>, key: impl Fn(&T) -> String) {
            let mut keys: BTreeSet<_> = rows.iter().map(&key).collect();
            rows.extend(nodes.into_iter().filter(|row| keys.insert(key(row))));
        }
        let info = page.page_info;
        if let Some(refresh) = &mut self.refresh {
            if !refresh
                .paging
                .accept(first, info.has_next_page, info.end_cursor, limit)
            {
                return Err("GitHub returned an invalid continuation.");
            }
            add(&mut refresh.rows, page.nodes, key);
            refresh.count += 1;
            if let Some(next) = &refresh.paging.next
                && refresh.count < self.count
            {
                return Ok(Some(next.clone()));
            }
            let refresh = self.refresh.take().unwrap();
            self.rows = refresh.rows;
            self.paging = refresh.paging;
            self.count = refresh.count;
            return Ok(None);
        }
        if !self
            .paging
            .accept(first, info.has_next_page, info.end_cursor, limit)
        {
            return Err("GitHub returned an invalid continuation.");
        }
        if first {
            self.rows.clear();
            self.count = 0;
        }
        add(&mut self.rows, page.nodes, key);
        self.count += 1;
        Ok(None)
    }
}

pub struct CheckSlot {
    pub head: Option<String>,
    pub rollup_state: Option<String>,
    pub details: Option<super::actions::Selection>,
    pub actions_reference: Option<ActionsReference>,
    pub rows: List<Check>,
}

impl CheckSlot {
    fn new() -> Self {
        Self {
            head: None,
            rollup_state: None,
            details: None,
            actions_reference: None,
            rows: List::default(),
        }
    }
}

struct Transfer {
    page: PatchPage,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct FileFocus {
    pub path: String,
    pub lines: Option<Lines>,
}

#[derive(Clone, PartialEq, Eq)]
struct ChecksMismatch {
    summary_head: String,
    last_issued_ticket: u64,
}

#[derive(PartialEq, Eq)]
enum ChecksRecovery {
    Current,
    NeedsSummary(ChecksMismatch),
    AwaitingSummary(ChecksMismatch),
}

pub struct State {
    pub link: Link,
    /// The signed-in login, shown on unsent comments. Permissions never use it.
    pub viewer: Option<String>,
    pub writes: super::review::Writes,
    pub section: Section,
    pub summary: Option<Summary>,
    pub activity: List<Activity>,
    pub activity_filter: Option<super::activity_filter::ActivityFilter>,
    pub picker: Option<super::picker::Picker>,
    /// Absent without the scope that reads teams.
    pub review_requests: Option<metadata::ReviewRequests>,
    pub project_items: Option<Page<metadata::ProjectItem>>,
    pub threads: List<Thread>,
    pub replies: BTreeMap<String, List<Comment>>,
    pub file_threads: List<Thread>,
    pub file_replies: BTreeMap<String, List<Comment>>,
    refresh_file_threads: bool,
    pub checks: CheckSlot,
    checks_recovery: ChecksRecovery,
    pub files: List<File>,
    viewed_files: viewed::ViewedFiles,
    pub changed_files: usize,
    pub revision: Option<Revision>,
    pub patches: Vec<Patch>,
    pub selected: Option<FileFocus>,
    pub comment_focus: Option<String>,
    pub navigation: u64,
    pub comment_navigation: u64,
    pub file_document: u64,
    pub conversation_version: u64,
    pub files_version: u64,
    pub collapsed: BTreeSet<String>,
    expanded: BTreeSet<String>,
    file_digests: BTreeMap<String, String>,
    pub file_data_epoch: u64,
    pub patch_data_epoch: u64,
    anchor_replies: usize,
    pub errors: BTreeMap<Resource, String>,
    pub renderer_error: Option<String>,
    pending: Option<Anchor>,
    order: Vec<Read>,
    active: BTreeMap<Resource, u64>,
    serial: u64,
    patch_transfer: Option<Transfer>,
    patch_pages: usize,
    patch_bytes: usize,
    patch_finished: bool,
    patch_refresh_pages: usize,
    patch_replacement: Vec<Patch>,
    replacement_bytes: usize,
}

impl State {
    pub fn new(link: Link) -> Self {
        let section = link.section;
        let pending = link.anchor.clone();
        let mut state = Self {
            link,
            viewer: None,
            writes: super::review::Writes::default(),
            section,
            pending,
            summary: None,
            activity: List::default(),
            activity_filter: None,
            picker: None,
            review_requests: None,
            project_items: None,
            threads: List::default(),
            replies: BTreeMap::new(),
            file_threads: List::default(),
            file_replies: BTreeMap::new(),
            refresh_file_threads: false,
            checks: CheckSlot::new(),
            checks_recovery: ChecksRecovery::Current,
            files: List::default(),
            viewed_files: viewed::ViewedFiles::default(),
            changed_files: 0,
            revision: None,
            patches: Vec::new(),
            selected: None,
            comment_focus: None,
            navigation: 0,
            comment_navigation: 0,
            file_document: 1,
            conversation_version: 1,
            files_version: 1,
            collapsed: BTreeSet::new(),
            expanded: BTreeSet::new(),
            file_digests: BTreeMap::new(),
            file_data_epoch: 0,
            patch_data_epoch: 0,
            anchor_replies: 0,
            errors: BTreeMap::new(),
            renderer_error: None,
            order: Vec::new(),
            active: BTreeMap::new(),
            serial: 0,
            patch_transfer: None,
            patch_pages: 0,
            patch_bytes: 0,
            patch_finished: false,
            patch_refresh_pages: 0,
            patch_replacement: Vec::new(),
            replacement_bytes: 0,
        };
        state.enter();
        state
    }

    pub fn present(&mut self, link: Link) {
        self.anchor_replies = 0;
        self.pending = link.anchor.clone();
        if self.section != link.section {
            self.checks.details = None;
        }
        self.section = link.section;
        self.link = link;
        self.enter();
    }

    pub fn select_section(&mut self, section: Section) {
        if self.section != section {
            self.pending = None;
            self.section = section;
            self.checks.details = None;
            self.enter();
        }
    }

    fn enter(&mut self) {
        if self.summary.is_none() {
            self.queue(Resource::Summary, None);
        }
        if self.section != Section::Files
            && self.checks_recovery == ChecksRecovery::Current
            && !self.checks.rows.paging.loaded
            && !self.errors.contains_key(&Resource::Checks)
        {
            self.queue(Resource::Checks, None);
        }
        match self.section {
            Section::Conversation => {
                if !self.activity.paging.loaded {
                    self.queue(Resource::Activity, None);
                }
                if !self.threads.paging.loaded {
                    self.queue(Resource::Threads, None);
                }
                self.load_metadata();
            }
            Section::Comments => {
                if !self.threads.paging.loaded {
                    self.queue(Resource::Threads, None);
                }
            }
            Section::Checks | Section::Merge => {}
            Section::Files => {
                if !self.files.paging.loaded {
                    self.queue(Resource::Files, None);
                }
                self.load_file_details();
            }
        }
    }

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

    pub fn refresh(&mut self) {
        self.renderer_error = None;
        self.restart(Resource::Summary);
        if self.section != Section::Files {
            self.refresh_checks();
        }
        match self.section {
            Section::Conversation | Section::Comments => {
                if self.section == Section::Conversation {
                    self.activity.begin_refresh();
                    self.restart(Resource::Activity);
                    self.restart(Resource::ReviewRequests);
                    self.restart(Resource::ProjectItems);
                }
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
            Section::Checks | Section::Merge => {}
            Section::Files => {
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
    }
}

#[cfg(test)]
mod tests;

use links::contains_lines;
