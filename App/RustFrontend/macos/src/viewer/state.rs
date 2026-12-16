mod review;

use super::wire::*;
use gh_rust_frontend::{
    dashboard::BackendFailure,
    viewer::{Anchor, Lines, Link, Paging, Section},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

const PAGE_LIMIT: usize = 80;
const CATALOG_LIMIT: usize = 30;
const TRANSFER_LIMIT: usize = 32 * 1024 * 1024;
const PATCH_LIMIT: usize = 16 * 1024 * 1024;
const ANCHOR_REPLY_LIMIT: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Resource {
    Summary,
    Activity,
    Threads,
    Replies(String),
    FileThreads,
    FileReplies(String),
    Checks,
    Files,
    Patch,
}

#[derive(Clone, Debug)]
pub(super) struct Read {
    pub resource: Resource,
    pub ticket: u64,
    pub after: Option<String>,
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
            Resource::Checks => ("checks", cursor),
            Resource::Files => ("files", cursor),
            Resource::Patch => ("patchPage", json!({"_0":self.patch,"offset":self.offset})),
        }
    }
}

pub(super) struct List<T> {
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

pub(super) struct CheckSlot {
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
pub(super) struct FileFocus {
    pub path: String,
    pub lines: Option<Lines>,
}

pub(super) struct State {
    pub link: Link,
    pub writes: super::review::Writes,
    pub section: Section,
    pub summary: Option<Summary>,
    pub activity: List<Activity>,
    pub threads: List<Thread>,
    pub replies: BTreeMap<String, List<Comment>>,
    pub file_threads: List<Thread>,
    pub file_replies: BTreeMap<String, List<Comment>>,
    refresh_file_threads: bool,
    pub checks: CheckSlot,
    pub files: List<File>,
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
            writes: super::review::Writes::default(),
            section,
            pending,
            summary: None,
            activity: List::default(),
            threads: List::default(),
            replies: BTreeMap::new(),
            file_threads: List::default(),
            file_replies: BTreeMap::new(),
            refresh_file_threads: false,
            checks: CheckSlot::new(),
            files: List::default(),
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
        match self.section {
            Section::Conversation => {
                if !self.activity.paging.loaded {
                    self.queue(Resource::Activity, None);
                }
                if !self.threads.paging.loaded {
                    self.queue(Resource::Threads, None);
                }
            }
            Section::Checks => {
                if !self.checks.rows.paging.loaded {
                    self.queue(Resource::Checks, None);
                }
            }
            Section::Files => {
                if !self.files.paging.loaded {
                    self.queue(Resource::Files, None);
                }
                self.load_file_threads();
                self.load_selected_patch();
            }
        }
    }

    pub fn refresh(&mut self) {
        self.renderer_error = None;
        self.restart(Resource::Summary);
        match self.section {
            Section::Conversation => {
                self.activity.begin_refresh();
                self.threads.begin_refresh();
                self.restart(Resource::Activity);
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
            Section::Checks => {
                self.checks.details = None;
                self.checks.rows.begin_refresh();
                self.restart(Resource::Checks);
            }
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
                self.restart(Resource::Files);
            }
        }
    }

    fn load_file_threads(&mut self) {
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
            Resource::Checks => &self.checks.rows.paging,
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
        }
    }

    pub fn drain(&mut self) -> Vec<Read> {
        std::mem::take(&mut self.order)
            .into_iter()
            .filter(|read| self.active.get(&read.resource) == Some(&read.ticket))
            .collect()
    }

    fn restart(&mut self, resource: Resource) {
        self.active.remove(&resource);
        self.queue(resource, None);
    }

    fn queue(&mut self, resource: Resource, after: Option<String>) {
        self.enqueue(resource, after, None, 0);
    }

    fn enqueue(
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
            patch,
            offset,
        });
    }

    pub fn focus_file(&mut self, path: String) {
        if !self.files.rows.iter().any(|file| file.path == path) {
            return;
        }
        self.pending = None;
        self.navigation += 1;
        self.selected = Some(FileFocus { path, lines: None });
        self.load_selected_patch();
    }

    pub fn is_collapsed(&self, file: &File) -> bool {
        if self.collapsed.contains(&file.path) {
            return true;
        }
        if self.expanded.contains(&file.path) {
            return false;
        }
        if file.viewer_viewed_state == "VIEWED" {
            return true;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|selection| selection.path == file.path)
        {
            return false;
        }
        !self.patches.iter().any(|patch| patch.filename == file.path)
    }

    pub fn toggle_file(&mut self, path: &str) {
        let Some(file) = self.files.rows.iter().find(|file| file.path == path) else {
            return;
        };
        if self.is_collapsed(file) {
            self.collapsed.remove(path);
            self.expanded.insert(path.to_owned());
            self.focus_file(path.to_owned());
        } else {
            self.expanded.remove(path);
            self.collapsed.insert(path.to_owned());
        }
        self.files_version += 1;
    }

    fn load_selected_patch(&mut self) {
        if self.section != Section::Files
            || self.patch_finished
            || self.files.refresh.is_some()
            || self.loading(&Resource::Patch)
        {
            return;
        }
        let Some(revision) = self.revision.clone() else {
            return;
        };
        // A transfer can pause when a Conversation tab takes over.
        if let Some(transfer) = &self.patch_transfer {
            let page = transfer.page.clone();
            let offset = transfer.bytes.len();
            self.enqueue(Resource::Patch, None, Some(page), offset);
            return;
        }
        let has_selected_patch = self.selected.as_ref().is_none_or(|selected| {
            self.collapsed.contains(&selected.path)
                || self
                    .patches
                    .iter()
                    .any(|patch| patch.filename == selected.path)
        });
        let refresh = self.patch_pages < self.patch_refresh_pages;
        if has_selected_patch && !refresh {
            return;
        }
        let number = self.patch_pages + 1;
        if number > self.changed_files.div_ceil(100).min(CATALOG_LIMIT) {
            return;
        }
        let page = PatchPage {
            id: Uuid::new_v4(),
            number,
            revision,
        };
        self.patch_transfer = Some(Transfer {
            page: page.clone(),
            bytes: Vec::new(),
        });
        self.enqueue(Resource::Patch, None, Some(page), 0);
    }

    pub fn complete(&mut self, read: Read, result: Result<Value, BackendFailure>) {
        if self.active.get(&read.resource) != Some(&read.ticket) {
            return;
        }
        self.active.remove(&read.resource);
        let first = read.after.is_none();
        let result = result
            .map_err(|error| error_text(&error))
            .and_then(|value| self.accept(&read, first, value).map_err(str::to_owned));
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
                    Resource::Files => self.files.fail(),
                    Resource::Patch => {
                        self.patch_transfer = None;
                        self.patch_finished = true;
                    }
                    Resource::Summary => {}
                }
                self.errors.insert(read.resource, error);
            }
        }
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
                if let Some(revision) = summary.revision() {
                    let changed = self.summary.as_ref().and_then(Summary::revision).as_ref()
                        != Some(&revision);
                    if changed
                        && self
                            .revision
                            .as_ref()
                            .is_some_and(|current| current != &revision)
                    {
                        self.reset_files();
                        if self.section == Section::Files {
                            self.restart(Resource::Files);
                        }
                    }
                    if self.checks.head.is_some() && self.checks.head != summary.head_ref_oid {
                        self.checks = CheckSlot::new();
                        self.active.remove(&Resource::Checks);
                        if self.section == Section::Checks {
                            self.queue(Resource::Checks, None);
                        }
                    }
                }
                self.summary = Some(summary);
                self.conversation_version += 1;
            }
            Resource::Activity => {
                self.conversation_version += 1;
                return self
                    .activity
                    .accept(decode(value)?, first, PAGE_LIMIT, |row| row.id.clone());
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
                let next =
                    threads.accept(decode(value)?, first, PAGE_LIMIT, |row| row.id.clone())?;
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
            Resource::Checks => {
                let page: ChecksPage = decode(value)?;
                if self
                    .summary
                    .as_ref()
                    .and_then(|summary| summary.head_ref_oid.as_ref())
                    .zip(page.head_ref_oid.as_ref())
                    .is_some_and(|(summary, checks)| summary != checks)
                {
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
                let replacement = first || self.files.refresh.is_some();
                let next = self
                    .files
                    .accept(page.files, first, CATALOG_LIMIT, |row| row.path.clone())?;
                if next.is_none() {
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
                    if self.selected.is_none()
                        && self.pending.is_none()
                        && let Some(file) = self.files.rows.first()
                    {
                        self.selected = Some(FileFocus {
                            path: file.path.clone(),
                            lines: None,
                        });
                    }
                    self.files_version += 1;
                    self.load_file_threads();
                    self.load_selected_patch();
                }
                return Ok(next);
            }
            Resource::Patch => self.accept_patch(read, decode(value)?)?,
        }
        Ok(None)
    }

    fn reset_files(&mut self) {
        self.files = List::default();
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
                Resource::Patch | Resource::FileThreads | Resource::FileReplies(_)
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

    fn accept_patch(&mut self, read: &Read, chunk: PatchChunk) -> Result<(), &'static str> {
        let Some(transfer) = &mut self.patch_transfer else {
            return Ok(());
        };
        let bytes = patch_bytes(&chunk.bytes).ok_or("The patch arrived in an invalid format.")?;
        let end = read.offset + bytes.len();
        if chunk.page != transfer.page
            || read.offset != transfer.bytes.len()
            || self.revision.as_ref() != Some(&chunk.page.revision)
            || end > TRANSFER_LIMIT
            || chunk
                .next_offset
                .is_some_and(|next| next != end || next >= TRANSFER_LIMIT)
        {
            return Err("The patch no longer belongs to the displayed revision.");
        }
        transfer.bytes.extend(bytes);
        if let Some(next) = chunk.next_offset {
            if self.section == Section::Files {
                self.enqueue(Resource::Patch, None, Some(chunk.page), next);
            }
            return Ok(());
        }
        let transfer = self.patch_transfer.take().unwrap();
        let nodes: Vec<Patch> = serde_json::from_slice(&transfer.bytes)
            .map_err(|_| "The patch could not be decoded.")?;
        let count = nodes.len();
        if count > 100 {
            return Err("GitHub returned too many patches in a page.");
        }
        let replacing = self.patch_refresh_pages > 0;
        let total = if replacing {
            &mut self.replacement_bytes
        } else {
            &mut self.patch_bytes
        };
        if *total + transfer.bytes.len() > PATCH_LIMIT {
            return Err("The loaded diffs reached their memory limit.");
        }
        *total += transfer.bytes.len();
        let patches = if replacing {
            &mut self.patch_replacement
        } else {
            &mut self.patches
        };
        patches.extend(nodes);
        self.patch_pages += 1;
        self.patch_finished =
            count < 100 || self.patch_pages >= self.changed_files.div_ceil(100).min(CATALOG_LIMIT);
        if replacing && (self.patch_pages >= self.patch_refresh_pages || self.patch_finished) {
            self.patches = std::mem::take(&mut self.patch_replacement);
            self.patch_bytes = self.replacement_bytes;
            self.patch_data_epoch += 1;
            self.patch_refresh_pages = 0;
            self.replacement_bytes = 0;
        }
        self.files_version += 1;
        self.load_selected_patch();
        Ok(())
    }

    pub fn resolve(&mut self, mut digest: impl FnMut(&str) -> Option<String>) -> Option<String> {
        match self.pending.clone()? {
            Anchor::Comment(anchor) => {
                let found = self
                    .activity
                    .rows
                    .iter()
                    .find_map(|row| {
                        let url = row.url.as_deref()?;
                        matches_comment(url, &self.link, &anchor).then(|| row.id.clone())
                    })
                    .or_else(|| {
                        self.replies
                            .values()
                            .flat_map(|list| &list.rows)
                            .find_map(|row| {
                                matches_comment(&row.url, &self.link, &anchor)
                                    .then(|| row.id.clone())
                            })
                    });
                if let Some(id) = found {
                    self.comment_focus = Some(id);
                    self.comment_navigation += 1;
                    self.pending = None;
                } else {
                    let mut resources = vec![Resource::Activity, Resource::Threads];
                    // Once the thread catalog is present, follow reply pages serially.
                    if anchor.starts_with("discussion_r")
                        && self.anchor_replies < ANCHOR_REPLY_LIMIT
                        && let Some((id, _)) = self.replies.iter().find(|(id, list)| {
                            list.paging.next.is_some()
                                && !self.errors.contains_key(&Resource::Replies((*id).clone()))
                        })
                    {
                        resources.push(Resource::Replies(id.clone()));
                    }
                    let mut waiting = false;
                    for resource in resources {
                        waiting |= self.loading(&resource);
                        if !self.loading(&resource) && !self.errors.contains_key(&resource) {
                            self.next(resource.clone());
                            let queued = self.loading(&resource);
                            if queued && matches!(resource, Resource::Replies(_)) {
                                self.anchor_replies += 1;
                            }
                            waiting |= queued;
                        }
                    }
                    if !waiting {
                        return self.fallback();
                    }
                }
            }
            Anchor::File {
                digest: expected,
                lines,
            } => {
                let found = self.files.rows.iter().find(|file| {
                    let current = self
                        .file_digests
                        .entry(file.path.clone())
                        .or_insert_with(|| digest(&file.path).unwrap_or_default());
                    *current == expected
                });
                if let Some(file) = found {
                    let path = file.path.clone();
                    let selection = FileFocus {
                        path: path.clone(),
                        lines,
                    };
                    if let Some(lines) = lines {
                        if let Some(patch) =
                            self.patches.iter().find(|patch| patch.filename == path)
                        {
                            if !patch
                                .patch
                                .as_ref()
                                .is_some_and(|patch| contains_lines(patch, lines))
                            {
                                return self.fallback();
                            }
                        } else {
                            self.selected = Some(FileFocus {
                                path: path.clone(),
                                lines: None,
                            });
                            self.collapsed.remove(&path);
                            self.load_selected_patch();
                            if self.loading(&Resource::Patch) || self.files.refresh.is_some() {
                                return None;
                            }
                            return self.fallback();
                        }
                    }
                    self.collapsed.remove(&path);
                    self.expanded.insert(path);
                    self.selected = Some(selection);
                    self.navigation += 1;
                    self.pending = None;
                    self.load_selected_patch();
                } else {
                    if !self.errors.contains_key(&Resource::Files) {
                        self.next(Resource::Files);
                    }
                    if !self.loading(&Resource::Files) {
                        return self.fallback();
                    }
                }
            }
        }
        None
    }

    fn fallback(&mut self) -> Option<String> {
        self.pending.take()?;
        Some(self.link.original.clone())
    }
}

fn matches_comment(url: &str, link: &Link, anchor: &str) -> bool {
    Link::parse(url).is_some_and(|candidate| {
        candidate.address == link.address
            && candidate.anchor == Some(Anchor::Comment(anchor.to_owned()))
    })
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, &'static str> {
    serde_json::from_value(value).map_err(|_| "The pull request response could not be read.")
}

fn error_text(error: &BackendFailure) -> String {
    match error {
        BackendFailure::AuthenticationRequired => {
            "Sign in to GitHub to load the pull request.".into()
        }
        BackendFailure::AccessDenied => "GitHub denied access to this pull request.".into(),
        BackendFailure::StaleReference => {
            "The pull request changed. Refresh to load its current revision.".into()
        }
        BackendFailure::RateLimited { .. } => {
            "GitHub rate limited this request. Try refreshing later.".into()
        }
        BackendFailure::Request { message, .. } => message.clone(),
        _ => "The pull request read did not finish. Refresh to try again.".into(),
    }
}

fn contains_lines(patch: &str, target: Lines) -> bool {
    patch
        .lines()
        .filter_map(|line| {
            let range = line.strip_prefix("@@ ")?.split_once(" @@")?.0;
            let (left, right) = range.split_once(' ')?;
            let range = if target.left {
                left.strip_prefix('-')?
            } else {
                right.strip_prefix('+')?
            };
            let (start, count) = range.split_once(',').unwrap_or((range, "1"));
            let start = start.parse::<u32>().ok()?;
            let count = count.parse::<u32>().ok()?;
            Some(start..start.checked_add(count)?)
        })
        .any(|range| range.contains(&target.first) && range.contains(&target.last))
}

#[cfg(all(test, feature = "render-fixture"))]
mod tests;
