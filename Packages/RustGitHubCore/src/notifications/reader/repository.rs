use super::response::{Decoder, Failure, ListingPage, Page, Row, Thread, WireComment};
use super::{Coverage, RepositoryRequest, RepositoryResult, ResponseFields, Signal};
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
}

impl RepositoryRead {
    pub fn new(index: usize, request: RepositoryRequest) -> Self {
        let coverage = request.initial_coverage();
        Self {
            index,
            request,
            coverage,
            listing: Pages::default(),
            rows: Vec::new(),
        }
    }

    pub fn advance(
        &mut self,
        step: Step,
        result: &Result<Arc<[u8]>, ReadError>,
        decoder: &Decoder<'_, impl ResponseFields>,
        max_pages: usize,
    ) -> Option<Step> {
        match step {
            Step::Listing { compact, cursor } => {
                let result = match result {
                    Ok(bytes) => decoder.listing(bytes),
                    Err(ReadError::HttpStatus(403 | 404)) => Err(Failure::Denied),
                    Err(_) => Err(Failure::Read),
                };
                self.advance_listing(compact, cursor.is_none(), result, max_pages)
            }
            Step::Threads {
                row,
                number,
                mut pages,
                ..
            } => {
                let progress = result
                    .as_deref()
                    .map_err(|_| Failure::Read)
                    .and_then(|bytes| decoder.threads(bytes))
                    .and_then(|page| pages.push(page, |node| node.id.clone(), max_pages))
                    .and_then(|cursor| {
                        if let Some(cursor) = cursor {
                            Ok(Some(Step::Threads {
                                row,
                                number,
                                cursor,
                                pages,
                            }))
                        } else {
                            self.finish_threads(
                                RowComments {
                                    row,
                                    remaining: pages.items.into(),
                                    comments: Vec::new(),
                                },
                                max_pages,
                            )
                            .and_then(|next| {
                                if next.is_some() {
                                    Ok(next)
                                } else {
                                    self.start_comments(row + 1, max_pages)
                                }
                            })
                        }
                    });
                self.comment_progress(progress)
            }
            Step::Replies {
                thread,
                mut pages,
                mut work,
                ..
            } => {
                let progress = result
                    .as_deref()
                    .map_err(|_| Failure::Read)
                    .and_then(|bytes| decoder.replies(bytes, &thread.id, &thread.path))
                    .and_then(|page| pages.push(page, |comment| comment.url.clone(), max_pages))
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
                            let next_row = work.row + 1;
                            self.finish_threads(work, max_pages).and_then(|next| {
                                if next.is_some() {
                                    Ok(next)
                                } else {
                                    self.start_comments(next_row, max_pages)
                                }
                            })
                        }
                    });
                self.comment_progress(progress)
            }
        }
    }

    fn advance_listing(
        &mut self,
        compact: bool,
        first: bool,
        page: Result<ListingPage, Failure>,
        max_pages: usize,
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
                .push(rows, |row| row.pull_request.number, max_pages)?;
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
                }
                if self.coverage.get(&Signal::UnresolvedComments) == Some(&Coverage::Complete) {
                    let progress = self.start_comments(0, max_pages);
                    return self.comment_progress(progress);
                }
                None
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

    fn start_comments(&mut self, start: usize, max_pages: usize) -> Result<Option<Step>, Failure> {
        for row in start..self.rows.len() {
            let item = &mut self.rows[row];
            let number = item.pull_request.number;
            if number <= 0 {
                return Err(Failure::Invalid);
            }
            let first = item.threads.take().ok_or(Failure::Invalid)?;
            let mut pages = Pages::default();
            if let Some(cursor) = pages.push(first, |thread| thread.id.clone(), max_pages)? {
                return Ok(Some(Step::Threads {
                    row,
                    number,
                    cursor,
                    pages,
                }));
            }
            let work = RowComments {
                row,
                remaining: pages.items.into(),
                comments: Vec::new(),
            };
            if let Some(next) = self.finish_threads(work, max_pages)? {
                return Ok(Some(next));
            }
        }
        Ok(None)
    }

    fn finish_threads(
        &mut self,
        mut work: RowComments,
        max_pages: usize,
    ) -> Result<Option<Step>, Failure> {
        while let Some(thread) = work.remaining.pop_front() {
            if !thread.active {
                continue;
            }
            let first = thread.comments.ok_or(Failure::Invalid)?;
            let mut pages = Pages::default();
            if let Some(cursor) = pages.push(first, |comment| comment.url.clone(), max_pages)? {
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

    fn comment_progress(&mut self, result: Result<Option<Step>, Failure>) -> Option<Step> {
        match result {
            Ok(step) => step,
            Err(_) => {
                self.mark(Signal::UnresolvedComments, Coverage::Partial);
                None
            }
        }
    }

    pub fn mark_incomplete(&mut self, step: &Step) {
        if matches!(step, Step::Listing { .. }) {
            self.coverage
                .values_mut()
                .for_each(|coverage| *coverage = Coverage::Partial);
        } else {
            self.mark(Signal::UnresolvedComments, Coverage::Partial);
        }
    }

    fn mark(&mut self, signal: Signal, state: Coverage) {
        if let Some(coverage) = self.coverage.get_mut(&signal) {
            *coverage = state;
        }
    }

    pub fn result(self) -> RepositoryResult {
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
    items: Vec<T>,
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
    fn push(
        &mut self,
        page: Page<T>,
        key: impl Fn(&T) -> K,
        max_pages: usize,
    ) -> Result<Option<String>, Failure> {
        if *self.total.get_or_insert(page.total) != page.total {
            return Err(Failure::Invalid);
        }
        let nodes = page.nodes.ok_or(Failure::Invalid)?;
        let empty = nodes.is_empty();
        for node in nodes {
            let node = node.ok_or(Failure::Invalid)?;
            if !self.seen.insert(key(&node)) {
                return Err(Failure::Invalid);
            }
            self.items.push(node);
        }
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
}
