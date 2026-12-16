//! Portable projections of the signed backend's dashboard and check data.

use crate::settings::{Category, PullRequestSort, Repository, RepositorySort};

/// Host-issued identity of the verified session and helper incarnation.
/// Stable across a quiet reconnect to the same helper and account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Authority(pub [u8; 16]);

/// One local dashboard subscription. The frontend allocates it before admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedId(pub u64);

/// One local read or command, distinct from a feed and from a v2 write identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DashboardScope {
    pub authority: Authority,
    pub feed: FeedId,
    pub category: Category,
}

/// Host-owned table entry for a dashboard-issued v2 reference. The host resolves
/// this only within the issuing scope. It must keep the original v2 reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DashboardReference(pub [u8; 16]);

#[derive(Clone, Debug)]
pub struct PullRequestAddress {
    pub repository: Repository,
    pub number: u64,
}

impl PartialEq for PullRequestAddress {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number && self.repository.id() == other.repository.id()
    }
}

impl Eq for PullRequestAddress {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckVerdict {
    Pending,
    Passed,
    Failed,
    Missing,
    Withheld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewVerdict {
    None,
    Required,
    Approved,
    ChangesRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mergeability {
    Conflicting,
    Mergeable,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardRow {
    pub address: PullRequestAddress,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub is_draft: bool,
    pub created_at_ms: Option<i64>,
    pub updated_at_ms: Option<i64>,
    pub review: ReviewVerdict,
    pub mergeability: Mergeability,
    pub verdict: CheckVerdict,
    pub reference: Option<DashboardReference>,
}

pub(crate) fn sort_rows(rows: &mut [&DashboardRow], sort: PullRequestSort) {
    rows.sort_by(|left, right| {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let newest_first = sort == PullRequestSort::CreatedNewestFirst;
        if sort == PullRequestSort::Title {
            return left
                .title
                .to_lowercase()
                .cmp(&right.title.to_lowercase())
                .then_with(|| right.address.number.cmp(&left.address.number));
        }
        let by_date = match (left.created_at_ms, right.created_at_ms) {
            (Some(left), Some(right)) if newest_first => right.cmp(&left),
            (Some(left), Some(right)) => left.cmp(&right),
            (Some(_), None) => Less,
            (None, Some(_)) => Greater,
            (None, None) => Equal,
        };
        by_date.then_with(|| {
            if newest_first {
                right.address.number.cmp(&left.address.number)
            } else {
                left.address.number.cmp(&right.address.number)
            }
        })
    });
}

#[derive(Debug)]
pub struct RepositorySection<'a> {
    pub repository: &'a Repository,
    pub rows: Vec<&'a DashboardRow>,
}

pub(crate) fn sort_sections(sections: &mut [RepositorySection<'_>], sort: RepositorySort) {
    let updated = |section: &RepositorySection<'_>| {
        section
            .rows
            .iter()
            .filter_map(|row| row.updated_at_ms)
            .max()
    };
    sections.sort_by(|left, right| {
        let by_setting = match sort {
            RepositorySort::ModifiedNewestFirst => updated(right).cmp(&updated(left)),
            RepositorySort::ModifiedOldestFirst => updated(left).cmp(&updated(right)),
            RepositorySort::NameAscending => left
                .repository
                .name()
                .to_lowercase()
                .cmp(&right.repository.name().to_lowercase()),
            RepositorySort::NameDescending => right
                .repository
                .name()
                .to_lowercase()
                .cmp(&left.repository.name().to_lowercase()),
            RepositorySort::TeamAscending => left
                .repository
                .owner()
                .to_lowercase()
                .cmp(&right.repository.owner().to_lowercase()),
            RepositorySort::TeamDescending => right
                .repository
                .owner()
                .to_lowercase()
                .cmp(&left.repository.owner().to_lowercase()),
        };
        by_setting.then_with(|| left.repository.id().cmp(&right.repository.id()))
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaBucket {
    Rest,
    GraphQl,
    Secondary,
}

/// Presentation-safe failures. Raw response bodies or credentials cannot cross
/// this boundary. The host supplies only safe user-facing messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendFailure {
    Unavailable,
    Incompatible,
    AuthenticationRequired,
    AccessDenied,
    Cancelled,
    StaleReference,
    RateLimited {
        bucket: QuotaBucket,
        retry_at_ms: Option<i64>,
    },
    Request {
        status: Option<u16>,
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DashboardSnapshot {
    Loading {
        last_good: Vec<DashboardRow>,
    },
    Ready {
        rows: Vec<DashboardRow>,
        warnings: Vec<DashboardWarning>,
    },
    Stale {
        last_good: Vec<DashboardRow>,
        failure: BackendFailure,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardWarning {
    pub address: Option<PullRequestAddress>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DashboardStatus {
    Idle,
    Loading,
    Fresh { warnings: Vec<DashboardWarning> },
    Failed(BackendFailure),
}

/// Initial lazy check payload for the shell. #187 owns its final presenter and
/// the richer mapping shared with the viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckDetails {
    pub entries: Vec<CheckEntry>,
    pub is_complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckEntry {
    pub name: String,
    pub verdict: CheckVerdict,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub context: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    #[default]
    Collapsed,
    Unavailable,
    Loading,
    Ready(CheckDetails),
    Failed(BackendFailure),
}
