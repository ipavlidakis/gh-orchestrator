//! Request planning, paging and read lifetimes for Settings catalogs.

pub mod driver;
mod jobs;
pub mod response;

use crate::reads::{Origin, Partition, ReadError, ReadKind, ReadRequest, ReadScope};
use jobs::JobPages;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const REPOSITORIES_PER_PAGE: usize = 100;
const RUN_SAMPLE_LIMIT: usize = 5;

/// A validated GitHub repository address with the supplied display spelling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repository(String);

impl Repository {
    /// Validates and trims both owner/name components before using them in a REST path.
    pub fn parse(full_name: &str) -> Result<Self, CatalogError> {
        let (owner, name) = full_name
            .split_once('/')
            .ok_or(CatalogError::InvalidRepository)?;
        let owner = owner.trim();
        let name = name.trim();
        for component in [owner, name] {
            if matches!(component, "" | "." | "..")
                || !component
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
            {
                return Err(CatalogError::InvalidRepository);
            }
        }
        Ok(Self(format!("{owner}/{name}")))
    }

    pub fn full_name(&self) -> &str {
        &self.0
    }
}

/// The workflow catalog fields used by Settings. URLs have already been decoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Workflow {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub state: String,
    pub html_url: Option<String>,
    pub badge_url: Option<String>,
}

/// The fields used to deduplicate a run's jobs and build the name catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Job {
    pub id: i64,
    pub name: String,
}

/// The available catalog reads. Repository discovery has account scope.
pub enum CatalogOperation {
    Repositories,
    /// The compatibility route returns the same catalog as a single terminal page.
    CompatibilityRepositories {
        after: Option<String>,
    },
    /// Checks that the account can read one repository.
    Repository(Repository),
    Workflows(Repository),
    JobNames {
        repository: Repository,
        workflow_id: i64,
    },
}

/// A typed page for one planned request. Raw response decoding belongs to the driver.
#[derive(Debug, Eq, PartialEq)]
pub enum CatalogPage {
    Repositories(Vec<String>),
    Repository(String),
    Workflows(Vec<Workflow>),
    Runs(Vec<i64>),
    Jobs {
        total_count: Option<i64>,
        jobs: Vec<Job>,
    },
}

/// Catalog data in display order. Both repository operations share this projection.
#[derive(Debug, Eq, PartialEq)]
pub enum CatalogResult {
    Repositories(Vec<Repository>),
    /// The repository with GitHub's spelling of its owner and name.
    Repository(Repository),
    Workflows(Vec<Workflow>),
    JobNames(Vec<String>),
}

#[derive(Debug, Eq, PartialEq)]
pub enum CatalogError {
    Unauthenticated,
    Unavailable,
    InvalidRepository,
    InvalidResponse,
    Read(ReadError),
}

/// Platform string semantics for Settings display ordering and name identity.
/// Rust owns which rows are retained and which comparisons are used.
pub trait CatalogCollation {
    /// Match Foundation's localized standard comparison, including numeric names.
    fn repositories(&self, left: &str, right: &str) -> Ordering;

    /// Match Foundation's localized case-insensitive comparison.
    fn display_names(&self, left: &str, right: &str) -> Ordering;

    /// Return a canonical key for the trimmed name's Swift `lowercased()` value.
    /// Canonically equivalent Unicode spellings must produce the same key.
    fn name_key(&self, name: &str) -> String;
}

/// Identifies one logical caller's read within its issuing catalog instance.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CatalogId(u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Step {
    Repositories(usize),
    Repository,
    Workflows,
    Runs,
    Jobs { sample: usize, page: usize },
}

impl Step {
    fn page_kind(self) -> CatalogPageKind {
        match self {
            Self::Repositories(_) => CatalogPageKind::Repositories,
            Self::Repository => CatalogPageKind::Repository,
            Self::Workflows => CatalogPageKind::Workflows,
            Self::Runs => CatalogPageKind::Runs,
            Self::Jobs { .. } => CatalogPageKind::Jobs,
        }
    }
}

/// Identifies a specific page, including its logical read and sampled run slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogRequestId {
    catalog: CatalogId,
    step: Step,
}

impl CatalogRequestId {
    pub fn catalog(self) -> CatalogId {
        self.catalog
    }
}

/// The decoder to select for this request's successful response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatalogPageKind {
    Repositories,
    Repository,
    Workflows,
    Runs,
    Jobs,
}

/// Admit this request through the existing coordinator using its pinned scope.
pub struct CatalogRequest {
    pub id: CatalogRequestId,
    pub scope: ReadScope,
    pub page_kind: CatalogPageKind,
    pub read: ReadRequest,
}

/// The disposition of a response. On terminal results cancel any sibling
/// subscriptions for that catalog ID. A pending read can have no new requests
/// when it is still waiting for a different sampled run.
pub enum CatalogProgress {
    Pending(Vec<CatalogRequest>),
    Finished(Result<CatalogResult, CatalogError>),
    Ignored,
}

/// Owns the in-flight Settings planner for one serial driver. The driver owns
/// transport subscriptions, decoding, and publication under the same scope.
pub struct SettingsCatalog {
    origin: Origin,
    api_prefix: String,
    scope: Option<ReadScope>,
    next_id: u64,
    reads: BTreeMap<CatalogId, PendingCatalog>,
}

impl SettingsCatalog {
    /// Use the configured REST origin and its already encoded base path, such
    /// as `""` or `"/api/v3"`.
    pub fn new(origin: Origin, api_prefix: &str) -> Self {
        Self {
            origin,
            api_prefix: api_prefix.trim_end_matches('/').into(),
            scope: None,
            next_id: 0,
            reads: BTreeMap::new(),
        }
    }

    /// Supply the coordinator's current authenticated scope after lifecycle
    /// changes. Cancel the subscriptions for each returned retired catalog ID.
    pub fn set_scope(&mut self, scope: Option<ReadScope>) -> Vec<CatalogId> {
        let scope = scope.filter(|scope| scope.partition() == Partition::Authenticated);
        if self.scope == scope {
            return Vec::new();
        }
        self.scope = scope;
        std::mem::take(&mut self.reads).into_keys().collect()
    }

    /// Retire the given repository's workflow and job reads. Discovery and
    /// other repositories remain in flight. Cancel the returned subscriptions.
    pub fn remove_repository(&mut self, repository: &Repository) -> Vec<CatalogId> {
        let mut retired = Vec::new();
        self.reads.retain(|id, pending| {
            let matches = pending.state.repository().is_some_and(|candidate| {
                candidate
                    .full_name()
                    .eq_ignore_ascii_case(repository.full_name())
            });
            if matches {
                retired.push(*id);
            }
            !matches
        });
        retired
    }

    /// Retire one caller's catalog, for example when refreshing a selection.
    /// Cancel its subscriptions when this reports an active read was removed.
    pub fn cancel(&mut self, id: CatalogId) -> bool {
        self.reads.remove(&id).is_some()
    }

    /// Recheck a queued page before subscribing it through the read coordinator.
    /// An already consumed or retired page must not be sent.
    pub fn is_pending(&self, request: &CatalogRequest) -> bool {
        self.awaits(request.scope, request.id)
    }

    fn awaits(&self, scope: ReadScope, id: CatalogRequestId) -> bool {
        self.scope == Some(scope)
            && self
                .reads
                .get(&id.catalog)
                .is_some_and(|pending| pending.awaiting.contains(&id.step))
    }

    /// Start a catalog read and return its first request. Results for concurrent
    /// callers retain separate lifetimes even when transport coalesces their reads.
    pub fn start(&mut self, operation: CatalogOperation) -> Result<CatalogRequest, CatalogError> {
        let scope = self.scope.ok_or(CatalogError::Unauthenticated)?;
        let (state, step) = match operation {
            CatalogOperation::Repositories
            | CatalogOperation::CompatibilityRepositories { after: None } => (
                State::Repositories {
                    rows: Vec::new(),
                    seen: HashSet::new(),
                },
                Step::Repositories(1),
            ),
            CatalogOperation::CompatibilityRepositories { after: Some(_) } => {
                return Err(CatalogError::Unavailable);
            }
            CatalogOperation::Repository(repository) => {
                (State::Repository(repository), Step::Repository)
            }
            CatalogOperation::Workflows(repository) => {
                (State::Workflows(repository), Step::Workflows)
            }
            CatalogOperation::JobNames {
                repository,
                workflow_id,
            } => (
                State::JobNames {
                    repository,
                    workflow_id,
                    runs: Vec::new(),
                },
                Step::Runs,
            ),
        };

        let id = CatalogId(self.next_id);
        self.next_id += 1;
        let request = self.request(scope, id, step, &state);
        self.reads.insert(
            id,
            PendingCatalog {
                state,
                awaiting: BTreeSet::from([step]),
            },
        );
        Ok(request)
    }

    /// Accept a decoded response once using its issuing scope and request ID.
    /// Before dispatch or publication across a scheduling boundary, recheck
    /// the authenticated scope and the caller's selection lifetime.
    pub fn complete(
        &mut self,
        scope: ReadScope,
        id: CatalogRequestId,
        response: Result<CatalogPage, CatalogError>,
        collation: &impl CatalogCollation,
    ) -> CatalogProgress {
        if self.scope != Some(scope) {
            return CatalogProgress::Ignored;
        }
        let Some(pending) = self.reads.get_mut(&id.catalog) else {
            return CatalogProgress::Ignored;
        };
        if !pending.awaiting.remove(&id.step) {
            return CatalogProgress::Ignored;
        }

        match response.and_then(|page| pending.state.advance(id.step, page, collation)) {
            Ok(Advance::Request(steps)) => {
                pending.awaiting.extend(steps.iter().copied());
                let state = &self.reads[&id.catalog].state;
                CatalogProgress::Pending(
                    steps
                        .into_iter()
                        .map(|step| self.request(scope, id.catalog, step, state))
                        .collect(),
                )
            }
            Ok(Advance::Finish(result)) => {
                self.reads.remove(&id.catalog);
                CatalogProgress::Finished(Ok(result))
            }
            Err(error) => {
                self.reads.remove(&id.catalog);
                CatalogProgress::Finished(Err(error))
            }
        }
    }

    fn request(
        &self,
        scope: ReadScope,
        id: CatalogId,
        step: Step,
        state: &State,
    ) -> CatalogRequest {
        let repository = || state.repository().unwrap().full_name();
        let (path, operation) = match step {
            Step::Repositories(page) => (
                format!(
                    "/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page={REPOSITORIES_PER_PAGE}&page={page}"
                ),
                "listRepositories",
            ),
            Step::Repository => (format!("/repos/{}", repository()), "getRepository"),
            Step::Workflows => (
                format!("/repos/{}/actions/workflows", repository()),
                "listWorkflows",
            ),
            Step::Runs => {
                let State::JobNames { workflow_id, .. } = state else {
                    unreachable!()
                };
                (
                    format!(
                        "/repos/{}/actions/workflows/{workflow_id}/runs",
                        repository()
                    ),
                    "listWorkflowRuns",
                )
            }
            Step::Jobs { sample, page } => {
                let State::JobNames { runs, .. } = state else {
                    unreachable!()
                };
                let run_id = runs[sample].run_id;
                let mut path = format!("/repos/{}/actions/runs/{run_id}/jobs", repository());
                if page > 1 {
                    path.push_str(&format!("?page={page}"));
                }
                (path, "listWorkflowRunJobs")
            }
        };
        let target = format!("{}{path}", self.api_prefix);
        CatalogRequest {
            id: CatalogRequestId { catalog: id, step },
            scope,
            page_kind: step.page_kind(),
            read: ReadRequest::new(self.origin.clone(), target, operation, ReadKind::Rest, None)
                .with_header("accept", "application/json"),
        }
    }
}

struct PendingCatalog {
    state: State,
    awaiting: BTreeSet<Step>,
}

enum State {
    Repositories {
        rows: Vec<Repository>,
        seen: HashSet<String>,
    },
    Repository(Repository),
    Workflows(Repository),
    JobNames {
        repository: Repository,
        workflow_id: i64,
        runs: Vec<JobPages>,
    },
}

enum Advance {
    Request(Vec<Step>),
    Finish(CatalogResult),
}

impl State {
    fn repository(&self) -> Option<&Repository> {
        match self {
            Self::Repositories { .. } => None,
            Self::Repository(repository)
            | Self::Workflows(repository)
            | Self::JobNames { repository, .. } => Some(repository),
        }
    }

    fn advance(
        &mut self,
        step: Step,
        reply: CatalogPage,
        collation: &impl CatalogCollation,
    ) -> Result<Advance, CatalogError> {
        match (self, step, reply) {
            (
                Self::Repositories { rows, seen },
                Step::Repositories(page),
                CatalogPage::Repositories(items),
            ) => {
                let full_page = items.len() == REPOSITORIES_PER_PAGE;
                let initial_count = rows.len();
                for item in items {
                    let repository =
                        Repository::parse(&item).map_err(|_| CatalogError::InvalidResponse)?;
                    if seen.insert(repository.full_name().to_ascii_lowercase()) {
                        rows.push(repository);
                    }
                }
                if full_page {
                    if initial_count == rows.len() {
                        return Err(CatalogError::InvalidResponse);
                    }
                    return Ok(Advance::Request(vec![Step::Repositories(page + 1)]));
                }
                rows.sort_by(|left, right| {
                    collation.repositories(left.full_name(), right.full_name())
                });
                Ok(Advance::Finish(CatalogResult::Repositories(
                    std::mem::take(rows),
                )))
            }
            (Self::Repository(requested), Step::Repository, CatalogPage::Repository(name)) => {
                let repository =
                    Repository::parse(&name).map_err(|_| CatalogError::InvalidResponse)?;
                if !repository
                    .full_name()
                    .eq_ignore_ascii_case(requested.full_name())
                {
                    return Err(CatalogError::InvalidResponse);
                }
                Ok(Advance::Finish(CatalogResult::Repository(repository)))
            }
            (Self::Workflows(_), Step::Workflows, CatalogPage::Workflows(mut workflows)) => {
                for workflow in &mut workflows {
                    workflow.name = workflow.name.trim().into();
                }
                workflows.retain(|workflow| !workflow.name.is_empty());
                workflows.sort_by(|left, right| collation.display_names(&left.name, &right.name));
                let mut seen = HashSet::new();
                workflows.retain(|workflow| seen.insert(collation.name_key(&workflow.name)));
                Ok(Advance::Finish(CatalogResult::Workflows(workflows)))
            }
            (Self::JobNames { runs, .. }, Step::Runs, CatalogPage::Runs(ids)) => {
                if ids.is_empty() {
                    return Ok(Advance::Finish(CatalogResult::JobNames(Vec::new())));
                }
                runs.extend(ids.into_iter().take(RUN_SAMPLE_LIMIT).map(JobPages::new));
                Ok(Advance::Request(
                    (0..runs.len())
                        .map(|sample| Step::Jobs { sample, page: 1 })
                        .collect(),
                ))
            }
            (
                Self::JobNames { runs, .. },
                Step::Jobs { sample, page },
                CatalogPage::Jobs { total_count, jobs },
            ) => {
                if runs[sample].advance(total_count, jobs)? {
                    return Ok(Advance::Request(vec![Step::Jobs {
                        sample,
                        page: page + 1,
                    }]));
                }
                if runs.iter().all(JobPages::is_complete) {
                    return Ok(Advance::Finish(CatalogResult::JobNames(jobs::names(
                        runs, collation,
                    ))));
                }
                Ok(Advance::Request(Vec::new()))
            }
            _ => Err(CatalogError::InvalidResponse),
        }
    }
}
