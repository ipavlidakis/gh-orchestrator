use super::catalog::{DashboardReference, RefreshScope};
use super::listing::{ListingCategory, ListingError, ListingPager, repository_parts};
use super::projection::{
    Check, MAX_MATCHES, MAX_PAGE_ROWS, Mergeable, Projection, ProjectionError, Review, RowInput,
};
use crate::reads::{Origin, ReadRequest};
use std::collections::BTreeMap;

/// Typed input from one collapsed GraphQL response. The driver admits only
/// accepted error paths and validates the wire types before supplying a page.
pub struct SearchPage<'a> {
    pub issue_count: i64,
    pub has_next_page: bool,
    pub end_cursor: Option<&'a str>,
    pub nodes: &'a [SearchNode<'a>],
    pub access: &'a [SearchAccess<'a>],
}

/// The decoded union value in a search result position.
pub enum SearchNode<'a> {
    Null,
    Other,
    PullRequest(PullRequestNode<'a>),
}

/// Fields from a collapsed pull request node. The decoder supplies the last
/// returned commit, preserves explicit null rollups, and validates URL and date values.
#[derive(Clone, Default)]
pub struct PullRequestNode<'a> {
    pub repository: Option<&'a str>,
    pub number: Option<i64>,
    pub title: Option<&'a str>,
    pub author: Option<&'a str>,
    pub url: Option<&'a str>,
    pub is_draft: Option<bool>,
    pub created_at: Option<&'a str>,
    pub updated_at: Option<&'a str>,
    pub review_decision: Option<&'a str>,
    pub mergeable: Option<&'a str>,
    pub head: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub rollup: SearchRollup<'a>,
    pub tally: Option<CheckTally>,
    pub comments: i64,
    pub labels: Vec<DashboardLabel>,
}

/// Passed and total checks on the head commit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckTally {
    pub passed: i64,
    pub total: i64,
}

/// A repository label with its 24-bit RGB color.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DashboardLabel {
    pub name: String,
    pub color: u32,
}

/// Presence of a rollup on the last commit.
#[derive(Clone, Copy, Default)]
pub enum SearchRollup<'a> {
    #[default]
    Unavailable,
    Absent,
    Reported(&'a str),
}

/// Accepted GraphQL access information for one search position.
pub struct SearchAccess<'a> {
    pub index: i64,
    pub kind: AccessKind,
    pub message: &'a str,
}

/// The recognized row and field error paths. A denied row must be null.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessKind {
    DeniedRow,
    Head,
    Checks,
}

/// Positive pull request number and repository address, with display casing.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DashboardAddress {
    pub owner: String,
    pub repository: String,
    pub number: i64,
}

/// A scoped partial-access warning. Field warnings may lack an address when
/// the error path cannot be associated with a pull request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccessWarning {
    pub page: usize,
    pub index: i64,
    pub kind: AccessKind,
    pub address: Option<DashboardAddress>,
    pub message: String,
}

/// A collapsed row issued by the selected backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DashboardRow {
    pub address: DashboardAddress,
    pub title: String,
    pub author: Option<String>,
    pub url: String,
    pub is_draft: bool,
    pub created_at: Option<String>,
    pub updated_at: String,
    pub review: Review,
    pub mergeable: Mergeable,
    pub checks: Check,
    /// Absent when the rollup is missing or withheld.
    pub tally: Option<CheckTally>,
    pub comments: i64,
    pub labels: Vec<DashboardLabel>,
    pub reference: Option<DashboardReference>,
    pub(super) head: Option<String>,
}

/// Completed listing. Warnings indicate partial access, even if all rows were withheld.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DashboardSnapshot {
    pub rows: Vec<DashboardRow>,
    pub warnings: Vec<AccessWarning>,
}

/// Failure to accept a decoded page. An invalid page invalidates the staged listing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageError {
    Paging(ListingError),
    Bounds,
    DeniedRow,
    NullRow,
    Repository,
    RequiredFields,
    Number,
}

impl From<ProjectionError> for PageError {
    fn from(error: ProjectionError) -> Self {
        match error {
            ProjectionError::Bounds => Self::Bounds,
            ProjectionError::NullRow => Self::NullRow,
            ProjectionError::Repository => Self::Repository,
            ProjectionError::RequiredFields => Self::RequiredFields,
            ProjectionError::Number => Self::Number,
        }
    }
}

#[derive(Default)]
struct AccessFlags {
    denied: bool,
    head: bool,
    checks: bool,
}

/// Staged dashboard refresh. Only the issuing catalog can publish it. The
/// runtime drops it on cancellation or any transport, throttle or decode error.
pub struct DashboardRefresh {
    pub(super) scope: RefreshScope,
    pager: Option<ListingPager>,
    projection: Projection,
    observed: BTreeMap<String, (String, String)>,
    staged: Option<DashboardSnapshot>,
    page_index: usize,
}

impl DashboardRefresh {
    pub(super) fn new(
        scope: RefreshScope,
        category: ListingCategory<'_>,
        origin: Origin,
        target: impl Into<String>,
        page_size: i64,
    ) -> Result<Self, ListingError> {
        let pager = ListingPager::new(origin, target, category, page_size)?;
        let mut observed = BTreeMap::new();
        if let ListingCategory::Observed(repositories) = category {
            for name in repositories {
                let (owner, repository) =
                    repository_parts(name).ok_or(ListingError::InvalidRepository)?;
                observed
                    .entry(repository_key(owner, repository))
                    .or_insert_with(|| (owner.into(), repository.into()));
            }
        }
        Ok(Self {
            scope,
            pager,
            projection: Projection::default(),
            observed,
            staged: Some(DashboardSnapshot::default()),
            page_index: 0,
        })
    }

    /// Returns only the next collapsed page request. Empty observed scope
    /// completes without a request or credential admission.
    pub fn request(&self) -> Option<ReadRequest> {
        self.staged.as_ref()?;
        self.pager.as_ref()?.request()
    }

    /// Applies metadata, rows and accepted access errors from the current page.
    /// Pass each accepted transport completion once, under the pinned read scope.
    pub fn accept_page(&mut self, page: SearchPage<'_>) -> Result<(), PageError> {
        if !self.is_paging() {
            return Err(PageError::Paging(ListingError::Finished));
        }
        let mut staged = self
            .staged
            .take()
            .ok_or(PageError::Paging(ListingError::Finished))?;
        self.project_page(&page, &mut staged)?;
        self.pager
            .as_mut()
            .expect("active pager")
            .advance(page.issue_count, page.has_next_page, page.end_cursor)
            .map_err(PageError::Paging)?;
        self.page_index += 1;
        self.staged = Some(staged);
        Ok(())
    }

    pub(super) fn is_awaiting_page(&self) -> bool {
        self.staged.is_some() && self.is_paging()
    }

    pub(super) fn invalidate(&mut self) {
        self.staged = None;
    }

    fn project_page(
        &mut self,
        page: &SearchPage<'_>,
        staged: &mut DashboardSnapshot,
    ) -> Result<(), PageError> {
        if page.nodes.len() > MAX_PAGE_ROWS {
            return Err(PageError::Bounds);
        }
        if page.issue_count > MAX_MATCHES as i64 {
            return Err(PageError::Paging(ListingError::SearchCap));
        }

        let mut access = Vec::new();
        access.resize_with(page.nodes.len(), AccessFlags::default);
        for warning in page.access {
            let index = usize::try_from(warning.index).ok();
            match warning.kind {
                AccessKind::DeniedRow => {
                    let Some(index) = index
                        .filter(|&index| matches!(page.nodes.get(index), Some(SearchNode::Null)))
                    else {
                        return Err(PageError::DeniedRow);
                    };
                    access[index].denied = true;
                }
                AccessKind::Head | AccessKind::Checks => {
                    if let Some(flags) = index.and_then(|index| access.get_mut(index)) {
                        flags.head |= warning.kind == AccessKind::Head;
                        flags.checks = true;
                    }
                }
            }
        }

        let mut addresses = Vec::with_capacity(page.nodes.len());
        for (node, flags) in page.nodes.iter().zip(access) {
            let (row, is_pull_request) = match node {
                SearchNode::PullRequest(row) => (row.clone(), true),
                _ => (PullRequestNode::default(), false),
            };
            let repository = row.repository.and_then(repository_parts);
            let key = repository.map(|(owner, name)| repository_key(owner, name));
            let address = match (repository, key.as_ref(), row.number) {
                (Some((owner, name)), Some(key), Some(number)) if number > 0 => {
                    let (owner, repository) = self
                        .observed
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| (owner.into(), name.into()));
                    Some(DashboardAddress {
                        owner,
                        repository,
                        number,
                    })
                }
                _ => None,
            };
            let metadata = match (row.title, row.url, row.is_draft, row.updated_at) {
                (Some(title), Some(url), Some(is_draft), Some(updated_at)) => {
                    Some((title, url, is_draft, updated_at))
                }
                _ => None,
            };
            let selection = self.projection.select(RowInput {
                number: row.number.unwrap_or_default(),
                repository_key: Ok(key.as_deref().unwrap_or_default()),
                head: Ok(row.head.unwrap_or_default()),
                commit_oid: Ok(row.commit.unwrap_or_default()),
                rollup_state: Ok(match row.rollup {
                    SearchRollup::Reported(state) => state,
                    _ => "",
                }),
                review_decision: Ok(row.review_decision.unwrap_or_default()),
                mergeable: Ok(row.mergeable.unwrap_or_default()),
                is_null: matches!(node, SearchNode::Null),
                is_pull_request,
                is_forbidden: flags.denied,
                is_head_withheld: flags.head,
                are_checks_withheld: flags.checks,
                has_required_fields: metadata.is_some(),
                rollup_is_absent: matches!(row.rollup, SearchRollup::Absent),
            })?;
            if selection.include {
                let address = address.clone().ok_or(PageError::Repository)?;
                let (title, url, is_draft, updated_at) =
                    metadata.ok_or(PageError::RequiredFields)?;
                staged.rows.push(DashboardRow {
                    address,
                    title: title.into(),
                    author: row.author.map(String::from),
                    url: url.into(),
                    is_draft,
                    created_at: row.created_at.map(String::from),
                    updated_at: updated_at.into(),
                    review: selection.review,
                    mergeable: selection.mergeable,
                    checks: selection.checks,
                    tally: row
                        .tally
                        .filter(|_| !matches!(selection.checks, Check::None | Check::Unavailable)),
                    comments: row.comments,
                    labels: row.labels,
                    reference: None,
                    head: row
                        .head
                        .filter(|_| selection.retain_head)
                        .map(str::to_ascii_lowercase),
                });
            }
            addresses.push(address);
        }

        staged.warnings.extend(page.access.iter().map(|warning| {
            AccessWarning {
                page: self.page_index,
                index: warning.index,
                kind: warning.kind,
                address: usize::try_from(warning.index)
                    .ok()
                    .and_then(|index| addresses.get(index))
                    .cloned()
                    .flatten(),
                message: warning.message.into(),
            }
        }));
        Ok(())
    }

    fn is_paging(&self) -> bool {
        self.pager.as_ref().is_some_and(ListingPager::has_request)
    }

    pub(super) fn finish(self) -> Option<DashboardSnapshot> {
        if self.is_paging() {
            return None;
        }
        let mut staged = self.staged?;
        // Swift groups by case-insensitive repository and preserves order within a group.
        staged
            .rows
            .sort_by_cached_key(|row| repository_key(&row.address.owner, &row.address.repository));
        Some(staged)
    }
}

fn repository_key(owner: &str, name: &str) -> String {
    format!("{owner}/{name}").to_ascii_lowercase()
}
