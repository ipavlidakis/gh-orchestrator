mod changes;
mod comments;
mod commits;
mod discuss;
pub use discuss::ENDED;
mod expand;
mod failure_text;
mod fields;
mod folding;
mod links;
mod merge;
mod patch;
mod picker;
mod reactions;
mod reads;
mod refresh;
mod review;
mod viewed;

pub use comments::{CommentFilter, CommentOptions, ThreadRow};
pub use commits::{COMMIT_LIMIT, Choice, Commits};
pub use expand::Expansion;
pub use merge::MergeStatus;
pub use picker::status_color;
pub use viewed::{ViewedAttempt, ViewedError, ViewedRequest};

use super::wire::*;
use gh_models::dashboard::BackendFailure;
use gh_presentation::{Anchor, Lines, Link, Paging, Section};
use serde::Deserialize;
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
    /// The new version of a file, at a head commit.
    FileText(String, String),
    Commits,
    CommitFiles,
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
            Resource::Patch | Resource::Commits | Resource::CommitFiles => {
                ("patchPage", json!({"_0":self.patch,"offset":self.offset}))
            }
            Resource::FileText(path, head) => ("fileText", json!({"path":path,"head":head})),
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

impl Transfer {
    fn new(page: PatchPage) -> Self {
        Self {
            page,
            bytes: Vec::new(),
        }
    }

    /// Takes one part of a page. Returns where the next part starts.
    fn add(
        &mut self,
        read: &Read,
        chunk: PatchChunk,
        revision: Option<&Revision>,
    ) -> Result<Option<usize>, &'static str> {
        let bytes = patch_bytes(&chunk.bytes).ok_or("The patch arrived in an invalid format.")?;
        let end = read.offset + bytes.len();
        if chunk.page != self.page
            || read.offset != self.bytes.len()
            || revision != Some(&chunk.page.revision)
            || end > TRANSFER_LIMIT
            || chunk
                .next_offset
                .is_some_and(|next| next != end || next >= TRANSFER_LIMIT)
        {
            return Err("The patch no longer belongs to the displayed revision.");
        }
        self.bytes.extend(bytes);
        Ok(chunk.next_offset)
    }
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
    /// The session that opened this pull request is over. Nothing goes to GitHub.
    pub ended: bool,
    /// The signed-in login, shown on unsent comments. Permissions never use it.
    pub viewer: Option<String>,
    pub writes: super::review::Writes,
    pub section: Section,
    pub summary: Option<Summary>,
    pub activity: List<Activity>,
    /// A change left the loaded timeline behind. Its rows and count stay until
    /// Conversation shows and reads it again.
    activity_stale: bool,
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
    /// By the path of the file.
    pub expansions: BTreeMap<String, Expansion>,
    pub commits: Commits,
    pub selected: Option<FileFocus>,
    pub comment_focus: Option<String>,
    pub navigation: u64,
    pub comment_navigation: u64,
    /// The thread that the person opened in Files changed.
    pub card_focus: Option<String>,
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
    refreshing: bool,
}

impl State {
    pub fn window_title(&self) -> String {
        format!(
            "{} #{}",
            self.link.address.repository.full_name(),
            self.link.address.number
        )
    }

    /// The window title where the system lists open windows, such as the Dock menu.
    pub fn listed_title(&self) -> String {
        let number = self.window_title();
        match &self.summary {
            Some(summary) => format!("{} · {number}", summary.title),
            None => number,
        }
    }

    pub fn new(link: Link) -> Self {
        let section = link.section;
        let pending = link.anchor.clone();
        let mut state = Self {
            link,
            ended: false,
            viewer: None,
            writes: super::review::Writes::default(),
            section,
            pending,
            summary: None,
            activity: List::default(),
            activity_stale: false,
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
            expansions: BTreeMap::new(),
            commits: Commits::default(),
            selected: None,
            comment_focus: None,
            navigation: 0,
            comment_navigation: 0,
            card_focus: None,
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
            refreshing: false,
        };
        state.enter();
        state
    }

    pub fn present(&mut self, link: Link) {
        self.anchor_replies = 0;
        self.card_focus = None;
        self.pending = link.anchor.clone();
        // A link leads into the diff of the pull request.
        self.choose_commit(None);
        if self.section != link.section {
            self.leave_section();
        }
        self.section = link.section;
        self.link = link;
        self.enter();
    }

    pub fn select_section(&mut self, section: Section) {
        if self.section != section {
            self.pending = None;
            self.leave_section();
            self.section = section;
            self.enter();
        }
    }

    fn leave_section(&mut self) {
        self.checks.details = None;
        // A closed picker belongs to a change that GitHub has not answered yet.
        if self.picker.as_ref().is_some_and(|picker| picker.open) {
            self.close_picker();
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
                } else if self.activity_stale {
                    self.refresh_activity();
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
}

#[cfg(test)]
mod tests;

use links::contains_lines;
