use super::actions::{ActionStep, Actions, Progress};
use super::response::{Decoder, Failure, ListingPage, Page, Row, Thread, WireComment};
use super::{Coverage, Endpoints, RepositoryRequest, RepositoryResult, ResponseFields, Signal};
use crate::notifications::{Comment, Snapshot};
use crate::reads::ReadError;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::Arc;

pub(super) enum Step {
    Listing {
        compact: bool,
        cursor: Option<String>,
    },
    Threads {
        row: usize,
        number: i64,
        cursor: String,
        pages: Pages<Thread, String>,
    },
    Replies {
        cursor: String,
        thread: ThreadLocation,
        pages: Pages<WireComment, String>,
        work: RowComments,
    },
    Actions(ActionStep),
}

pub(super) struct ThreadLocation {
    pub id: String,
    path: String,
}

pub(super) struct RowComments {
    row: usize,
    remaining: VecDeque<Thread>,
    comments: Vec<Comment>,
}

pub(super) struct RepositoryRead {
    pub index: usize,
    pub request: RepositoryRequest,
    coverage: BTreeMap<Signal, Coverage>,
    listing: Pages<Row, i64>,
    rows: Vec<Row>,
    max_pages: usize,
    actions: Actions,
    actions_eligible: bool,
}

impl RepositoryRead {
    pub fn new(index: usize, request: RepositoryRequest, endpoints: &Endpoints) -> Self {
        let coverage = request.initial_coverage();
        let max_pages = endpoints.maximum_pages_per_connection.max(1);
        Self {
            index,
            request,
            coverage,
            listing: Pages::default(),
            rows: Vec::new(),
            max_pages,
            actions: Actions::new(endpoints.maximum_runs_per_repository, max_pages),
            actions_eligible: false,
        }
    }

    pub fn advance(
        &mut self,
        step: Step,
        result: &Result<Arc<[u8]>, ReadError>,
        decoder: &Decoder<'_, impl ResponseFields>,
    ) -> Option<Step> {
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => return self.reject(step, error),
        };
        match step {
            Step::Listing { compact, cursor } => {
                self.advance_listing(compact, cursor.is_none(), decoder.listing(bytes))
            }
            Step::Threads {
                row,
                number,
                mut pages,
                ..
            } => {
                let progress = decoder
                    .threads(bytes)
                    .and_then(|page| pages.push(page, |node| node.id.clone(), self.max_pages))
                    .and_then(|cursor| {
                        if let Some(cursor) = cursor {
                            Ok(Some(Step::Threads {
                                row,
                                number,
                                cursor,
                                pages,
                            }))
                        } else {
                            self.finish_threads(RowComments {
                                row,
                                remaining: pages.items.into(),
                                comments: Vec::new(),
                            })
                        }
                    });
                self.after_comments(row, progress)
            }
            Step::Replies {
                thread,
                mut pages,
                mut work,
                ..
            } => {
                let row = work.row;
                let progress = decoder
                    .replies(bytes, &thread.id, &thread.path)
                    .and_then(|page| {
                        pages.push(page, |comment| comment.url.clone(), self.max_pages)
                    })
                    .and_then(|cursor| {
                        if let Some(cursor) = cursor {
                            Ok(Some(Step::Replies {
                                cursor,
                                thread,
                                pages,
                                work,
                            }))
                        } else {
                            work.comments.extend(
                                pages
                                    .items
                                    .into_iter()
                                    .filter_map(|comment| comment.map(&thread.path)),
                            );
                            self.finish_threads(work)
                        }
                    });
                self.after_comments(row, progress)
            }
            Step::Actions(step) => {
                let row = step.row();
                let progress = self.actions.complete(step, bytes, decoder, &self.request);
                self.action_progress(progress)
                    .or_else(|| self.start_rows(row + 1))
            }
        }
    }

    pub fn reject(&mut self, step: Step, error: &ReadError) -> Option<Step> {
        match step {
            Step::Listing { compact, cursor } => {
                let failure = if matches!(error, ReadError::HttpStatus(403 | 404)) {
                    Failure::Denied
                } else {
                    Failure::Read
                };
                self.advance_listing(compact, cursor.is_none(), Err(failure))
            }
            Step::Threads { row, .. } => self.after_comments(row, Err(Failure::Read)),
            Step::Replies { work, .. } => self.after_comments(work.row, Err(Failure::Read)),
            Step::Actions(step) => {
                let row = step.row();
                let progress = self.actions.reject(step);
                self.action_progress(progress)
                    .or_else(|| self.start_rows(row + 1))
            }
        }
    }

    fn advance_listing(
        &mut self,
        compact: bool,
        first: bool,
        page: Result<ListingPage, Failure>,
    ) -> Option<Step> {
        let cursor = page.and_then(|page| {
            if first && page.archived {
                return Ok(None);
            }
            if page.archived {
                return Err(Failure::Invalid);
            }
            let rows = page.rows.ok_or(Failure::Invalid)?;
            let cursor = self
                .listing
                .push(rows, |row| row.pull_request.number, self.max_pages)?;
            for signal in page.incomplete {
                self.mark(signal, Coverage::Partial);
            }
            Ok(cursor)
        });
        match cursor {
            Ok(Some(cursor)) => Some(Step::Listing {
                compact,
                cursor: Some(cursor),
            }),
            Ok(None) => {
                self.rows = std::mem::take(&mut self.listing.items);
                if compact && !self.rows.is_empty() {
                    self.mark(Signal::UnresolvedComments, Coverage::Partial);
                    self.mark(Signal::WorkflowRuns, Coverage::Partial);
                    self.mark(Signal::WorkflowJobs, Coverage::Partial);
                }
                self.actions_eligible = self.request.requests_actions()
                    && [Signal::WorkflowRuns, Signal::WorkflowJobs]
                        .into_iter()
                        .all(|signal| {
                            self.coverage
                                .get(&signal)
                                .is_none_or(|&coverage| coverage == Coverage::Complete)
                        });
                self.start_rows(0)
            }
            Err(Failure::Invalid) if !compact && self.request.reads_details() => {
                self.listing = Pages::default();
                self.coverage = self.request.initial_coverage();
                Some(Step::Listing {
                    compact: true,
                    cursor: None,
                })
            }
            Err(failure) => {
                self.coverage.values_mut().for_each(|coverage| {
                    *coverage = if matches!(failure, Failure::Denied) {
                        Coverage::Denied
                    } else {
                        Coverage::Partial
                    };
                });
                None
            }
        }
    }

    fn start_rows(&mut self, start: usize) -> Option<Step> {
        for row in start..self.rows.len() {
            if self.coverage.get(&Signal::UnresolvedComments) == Some(&Coverage::Complete) {
                match self.start_comments(row) {
                    Ok(Some(step)) => return Some(step),
                    Ok(None) => (),
                    Err(_) => self.mark(Signal::UnresolvedComments, Coverage::Partial),
                }
            }
            if let Some(step) = self.start_actions(row) {
                return Some(step);
            }
        }
        None
    }

    fn start_comments(&mut self, row: usize) -> Result<Option<Step>, Failure> {
        let item = &mut self.rows[row];
        let number = item.pull_request.number;
        if number <= 0 {
            return Err(Failure::Invalid);
        }
        let first = item.threads.take().ok_or(Failure::Invalid)?;
        let mut pages = Pages::default();
        if let Some(cursor) = pages.push(first, |thread| thread.id.clone(), self.max_pages)? {
            return Ok(Some(Step::Threads {
                row,
                number,
                cursor,
                pages,
            }));
        }
        self.finish_threads(RowComments {
            row,
            remaining: pages.items.into(),
            comments: Vec::new(),
        })
    }

    fn finish_threads(&mut self, mut work: RowComments) -> Result<Option<Step>, Failure> {
        while let Some(thread) = work.remaining.pop_front() {
            if !thread.active {
                continue;
            }
            let first = thread.comments.ok_or(Failure::Invalid)?;
            let mut pages = Pages::default();
            if let Some(cursor) =
                pages.push(first, |comment| comment.url.clone(), self.max_pages)?
            {
                let thread = ThreadLocation {
                    id: thread.id,
                    path: thread.path,
                };
                return Ok(Some(Step::Replies {
                    cursor,
                    thread,
                    pages,
                    work,
                }));
            }
            work.comments.extend(
                pages
                    .items
                    .into_iter()
                    .filter_map(|comment| comment.map(&thread.path)),
            );
        }
        self.rows[work.row].pull_request.comments = work.comments;
        Ok(None)
    }

    fn after_comments(
        &mut self,
        row: usize,
        result: Result<Option<Step>, Failure>,
    ) -> Option<Step> {
        match result {
            Ok(Some(step)) => return Some(step),
            Ok(None) => (),
            Err(_) => self.mark(Signal::UnresolvedComments, Coverage::Partial),
        }
        self.start_actions(row).or_else(|| self.start_rows(row + 1))
    }

    fn start_actions(&mut self, row: usize) -> Option<Step> {
        if !self.actions_eligible {
            return None;
        }
        let progress = self.actions.start(row, &mut self.rows[row], &self.request);
        self.action_progress(progress)
    }

    fn action_progress(&mut self, progress: Progress) -> Option<Step> {
        match progress {
            Progress::Next(step) => Some(Step::Actions(step)),
            Progress::Done { row, workflows } => {
                self.rows[row].pull_request.workflows = workflows;
                None
            }
        }
    }

    fn mark(&mut self, signal: Signal, state: Coverage) {
        if let Some(coverage) = self.coverage.get_mut(&signal) {
            *coverage = state;
        }
    }

    pub fn result(mut self) -> RepositoryResult {
        if !self.actions.runs_complete {
            self.mark(Signal::WorkflowRuns, Coverage::Partial);
        }
        if !self.actions.jobs_complete {
            self.mark(Signal::WorkflowJobs, Coverage::Partial);
        }
        let complete_triggers = self
            .request
            .triggers
            .into_iter()
            .filter(|&trigger| {
                self.coverage.get(&Signal::from(trigger)) == Some(&Coverage::Complete)
            })
            .collect();
        RepositoryResult {
            snapshot: Snapshot {
                repository: self.request.repository.full_name().to_owned(),
                pull_requests: self.rows.into_iter().map(|row| row.pull_request).collect(),
                complete_triggers,
            },
            coverage: self.coverage,
        }
    }
}

pub(super) struct Pages<T, K> {
    total: Option<usize>,
    pub items: Vec<T>,
    seen: HashSet<K>,
    cursors: HashSet<String>,
}

impl<T, K> Default for Pages<T, K> {
    fn default() -> Self {
        Self {
            total: None,
            items: Vec::new(),
            seen: HashSet::new(),
            cursors: HashSet::new(),
        }
    }
}

impl<T, K: Eq + Hash> Pages<T, K> {
    pub fn push(
        &mut self,
        page: Page<T>,
        key: impl Fn(&T) -> K,
        max_pages: usize,
    ) -> Result<Option<String>, Failure> {
        let nodes = page.nodes.ok_or(Failure::Invalid)?;
        let empty = nodes.is_empty();
        self.append(page.total, nodes, key)?;
        if !page.has_next {
            return if self.items.len() == page.total {
                Ok(None)
            } else {
                Err(Failure::Invalid)
            };
        }
        let cursor = page
            .cursor
            .filter(|cursor| !cursor.is_empty())
            .ok_or(Failure::Invalid)?;
        if empty
            || self.items.len() >= page.total
            || self.cursors.len() + 1 >= max_pages
            || !self.cursors.insert(cursor.clone())
        {
            return Err(Failure::Invalid);
        }
        Ok(Some(cursor))
    }

    pub fn append(
        &mut self,
        total: usize,
        nodes: impl IntoIterator<Item = Option<T>>,
        key: impl Fn(&T) -> K,
    ) -> Result<(), Failure> {
        if *self.total.get_or_insert(total) != total {
            return Err(Failure::Invalid);
        }
        for node in nodes {
            let node = node.ok_or(Failure::Invalid)?;
            if self.items.len() >= total || !self.seen.insert(key(&node)) {
                return Err(Failure::Invalid);
            }
            self.items.push(node);
        }
        Ok(())
    }
}
