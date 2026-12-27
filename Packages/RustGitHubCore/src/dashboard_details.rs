//! Scoped lazy dashboard reads through the authenticated read coordinator.

mod actions;
pub mod attempts;
mod request;
mod response;

use crate::dashboard::{
    CatalogError, Check, DashboardCatalog, DashboardGeneration, DashboardReference,
};
use crate::reads::{
    Clock, Completion, Origin, Partition, ReadCoordinator, ReadError, ReadScope, Subscription,
    Transport,
};
pub use actions::{
    ActionsJobTarget, CheckDetails, DetailUrlParts, WorkflowJob, WorkflowJobsError, WorkflowRun,
    WorkflowStep,
};
use actions::{CheckContexts, JobEnrichment, WorkflowMetadata};
use response::{CheckRuns, CommitStatuses, Decoder};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::SystemTime;

/// Parsed endpoint inputs and the transport's maximum decoded response size.
pub struct DetailEndpoints {
    pub rest_origin: Origin,
    pub rest_base_path: String,
    pub graphql_origin: Origin,
    pub graphql_target: String,
    pub maximum_response_bytes: usize,
    /// Maximum ordinary job pages per workflow before a typed failure.
    pub maximum_job_pages: usize,
}

/// Mechanical field conversions using the host's GitHub URL and date rules.
pub trait DetailFields {
    /// Decode and normalize a JSON string as a URL.
    fn url(&self, value: &str) -> Option<String>;
    /// Obtain the platform path and URL components of a decoded Actions link.
    fn url_parts(&self, value: &str) -> Option<DetailUrlParts>;
    /// Decode a GitHub ISO-8601 timestamp, including fractional seconds.
    fn date(&self, value: &str) -> Option<SystemTime>;
}

/// The current dashboard generation and catalog from the serial runtime.
#[derive(Clone, Copy)]
pub struct DashboardScope<'a> {
    pub catalog: &'a DashboardCatalog,
    pub generation: DashboardGeneration,
}

/// Select a lazy read. Connection sizes are clamped to GitHub's 1–100 range.
#[derive(Clone, Copy)]
pub enum DetailRead {
    Checks {
        verdict: Check,
        context_limit: i64,
    },
    ReviewComments {
        thread_limit: i64,
        comment_limit: i64,
    },
}

/// One check run or status context outside the grouped workflows.
#[derive(Debug, Eq, PartialEq)]
pub struct ExternalCheck {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
    pub summary: Option<String>,
    pub actions_target: Option<ActionsJobTarget>,
}

/// A comment with enough metadata to display in the unresolved review list.
#[derive(Debug, Eq, PartialEq)]
pub struct ReviewComment {
    pub url: String,
    pub author_login: String,
    pub body: String,
    pub file: String,
    pub author_avatar_url: Option<String>,
    pub created_at: Option<SystemTime>,
}

#[derive(Debug, Eq, PartialEq)]
/// The complete result for one lazy selection.
pub enum DetailResult {
    Checks(CheckDetails),
    ReviewComments {
        thread_count: usize,
        comments: Vec<ReviewComment>,
    },
}

#[derive(Debug, Eq, PartialEq)]
/// Admission, transport, or response failure for a lazy read.
pub enum DetailError {
    Unauthenticated,
    ChangedSession,
    MissingHead,
    ChangedHead,
    MissingPullRequest,
    Reference(CatalogError),
    Read(ReadError),
    Json(crate::json::Error),
    InvalidResponse(&'static str),
    GraphQlRejected(Vec<String>),
    /// The workflow jobs terminal includes its originating run.
    WorkflowJobs {
        run_id: i64,
        error: WorkflowJobsError,
    },
}

/// Identifies a caller in this driver.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DetailId(u64);

/// Route this outcome to the original caller. Before deferred publication,
/// recheck the caller, scope, and reference with the same authorities.
#[derive(Debug, Eq, PartialEq)]
pub struct DetailTerminal {
    pub id: DetailId,
    pub scope: ReadScope,
    pub reference: DashboardReference,
    pub result: Result<DetailResult, DetailError>,
}

/// Serial driver for dashboard details. Use it with the same coordinator and
/// catalog used to publish the listing. Route shared read completions back to
/// this driver and cancel a caller's ID if its request ends early.
pub struct DashboardDetails {
    endpoints: DetailEndpoints,
    next_id: u64,
    pending: BTreeMap<DetailId, Operation>,
}

impl DashboardDetails {
    /// Create a driver with no outstanding operations or feature-owned cache.
    pub fn new(endpoints: DetailEndpoints) -> Self {
        Self {
            endpoints,
            next_id: 0,
            pending: BTreeMap::new(),
        }
    }

    /// Resolve a listed row before any HTTP. Pass its optional reference
    /// unchanged; a row without an available head has no reference.
    pub fn start<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        dashboard: DashboardScope<'_>,
        reference: Option<&DashboardReference>,
        read: DetailRead,
    ) -> Result<DetailId, DetailError> {
        let scope = reads
            .scope(Partition::Authenticated)
            .ok_or(DetailError::Unauthenticated)?;
        let reference = reference.ok_or(DetailError::MissingHead)?;
        let reference = resolve(reads, dashboard, scope, reference)?.clone();
        let initial;
        let phase = match read {
            DetailRead::Checks {
                verdict,
                context_limit,
            } => {
                let limit = context_limit.clamp(1, 100) as usize;
                initial = vec![Route::CheckRuns(limit), Route::Statuses(limit)];
                Phase::Rest(RestPair {
                    verdict,
                    limit,
                    checks: None,
                    statuses: None,
                })
            }
            DetailRead::ReviewComments {
                thread_limit,
                comment_limit,
            } => {
                initial = vec![Route::Comments(
                    thread_limit.clamp(1, 100),
                    comment_limit.clamp(1, 100),
                )];
                Phase::Comments
            }
        };
        let mut operation = Operation {
            scope,
            reference,
            phase,
            subscriptions: Vec::new(),
        };
        for route in initial {
            if let Err(error) = operation.subscribe(reads, &self.endpoints, route) {
                operation.cancel_subscriptions(reads);
                return Err(error);
            }
        }
        let id = DetailId(self.next_id);
        self.next_id += 1;
        self.pending.insert(id, operation);
        Ok(id)
    }

    /// Apply one coordinator completion. Unrelated or duplicate completions
    /// are ignored. Retired scopes and references cannot dispatch or publish.
    pub fn complete<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        dashboard: DashboardScope<'_>,
        completion: &Completion,
        fields: &impl DetailFields,
    ) -> Option<DetailTerminal> {
        let (id, index) = self.pending.iter().find_map(|(&id, operation)| {
            if operation.scope != completion.scope {
                return None;
            }
            operation
                .subscriptions
                .iter()
                .position(|(subscription, _)| *subscription == completion.subscription)
                .map(|index| (id, index))
        })?;
        let mut operation = self.pending.remove(&id).unwrap();
        let (_, route) = operation.subscriptions.swap_remove(index);
        let decoder = Decoder {
            fields,
            max_bytes: self.endpoints.maximum_response_bytes,
        };
        let progress = resolve(reads, dashboard, operation.scope, &operation.reference)
            .and_then(|_| {
                operation.advance(
                    route,
                    &completion.result,
                    &decoder,
                    self.endpoints.maximum_job_pages,
                )
            })
            .and_then(|progress| match progress {
                Progress::Waiting => Ok(None),
                Progress::Send(route) => {
                    operation.subscribe(reads, &self.endpoints, route)?;
                    Ok(None)
                }
                Progress::SendMany(routes) => {
                    for route in routes {
                        operation.subscribe(reads, &self.endpoints, route)?;
                    }
                    Ok(None)
                }
                Progress::Done(result) => Ok(Some(result)),
            });
        match progress {
            Ok(None) => {
                self.pending.insert(id, operation);
                None
            }
            Ok(Some(result)) => Some(operation.finish(reads, id, Ok(result))),
            Err(error) => Some(operation.finish(reads, id, Err(error))),
        }
    }

    /// Cancel only this caller's subscriptions and return its terminal once.
    pub fn cancel<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: DetailId,
    ) -> Option<DetailTerminal> {
        self.pending.remove(&id).map(|operation| {
            operation.finish(reads, id, Err(DetailError::Read(ReadError::Cancelled)))
        })
    }
}

fn resolve<'a, C: Clock, T: Transport>(
    reads: &ReadCoordinator<C, T>,
    dashboard: DashboardScope<'a>,
    scope: ReadScope,
    reference: &DashboardReference,
) -> Result<&'a DashboardReference, DetailError> {
    if !reads.is_current(scope)
        || reads.retained_authenticated_identity() != Some(reference.generation.account)
    {
        return Err(DetailError::ChangedSession);
    }
    dashboard
        .catalog
        .resolve(dashboard.generation, reference)
        .map_err(DetailError::Reference)
}

#[derive(Clone, Copy)]
enum Route {
    CheckRuns(usize),
    Statuses(usize),
    Fallback(usize),
    Confirm,
    Metadata,
    Jobs {
        slot: usize,
        run_id: i64,
        page: usize,
    },
    Comments(i64, i64),
}

enum Phase {
    Rest(RestPair),
    Fallback,
    Metadata {
        contexts: CheckContexts,
        limit: usize,
    },
    Jobs(JobEnrichment),
    Confirm(CheckDetails),
    Comments,
}

enum Progress {
    Waiting,
    Send(Route),
    SendMany(Vec<Route>),
    Done(DetailResult),
}

struct Operation {
    scope: ReadScope,
    reference: DashboardReference,
    phase: Phase,
    subscriptions: Vec<(Subscription, Route)>,
}

impl Operation {
    fn subscribe<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        endpoints: &DetailEndpoints,
        route: Route,
    ) -> Result<(), DetailError> {
        let request = endpoints
            .request(&self.reference, route)
            .with_maximum_response_bytes(endpoints.maximum_response_bytes);
        let subscription = reads
            .subscribe(self.scope, request)
            .map_err(|error| match route {
                Route::Jobs { run_id, .. } => job_read_error(run_id, error),
                _ => DetailError::Read(error),
            })?;
        self.subscriptions.push((subscription, route));
        Ok(())
    }

    fn advance(
        &mut self,
        route: Route,
        bytes: &Result<Arc<[u8]>, ReadError>,
        decoder: &Decoder<'_, impl DetailFields>,
        maximum_job_pages: usize,
    ) -> Result<Progress, DetailError> {
        let head = &self.reference.head;
        let progress = match &mut self.phase {
            Phase::Rest(pair) => {
                match route {
                    Route::CheckRuns(_) => {
                        pair.checks = Some(rest_reply(bytes, |body| decoder.check_runs(body)))
                    }
                    Route::Statuses(_) => {
                        pair.statuses = Some(rest_reply(bytes, |body| decoder.statuses(body)))
                    }
                    _ => unreachable!(),
                }
                let Some(outcome) = pair.join(head)? else {
                    return Ok(Progress::Waiting);
                };
                match outcome {
                    RestOutcome::Fallback => {
                        let limit = pair.limit;
                        self.fallback(limit)
                    }
                    RestOutcome::Contexts(mut contexts) => {
                        let limit = pair.limit;
                        match contexts
                            .resolve_rest_workflows(&self.reference.address, decoder.fields)
                        {
                            Err(()) => self.fallback(limit),
                            Ok(true) => {
                                self.phase = Phase::Metadata { contexts, limit };
                                Progress::Send(Route::Metadata)
                            }
                            Ok(false) => self.enrich(
                                contexts,
                                BTreeMap::new(),
                                decoder.fields,
                                maximum_job_pages,
                            ),
                        }
                    }
                }
            }
            Phase::Metadata { contexts, limit } => {
                let limit = *limit;
                match rest_reply(bytes, |body| decoder.workflow_metadata(body))? {
                    Some(metadata) if contexts.admits_metadata(&metadata) => {
                        let contexts = std::mem::take(contexts);
                        self.enrich(contexts, metadata, decoder.fields, maximum_job_pages)
                    }
                    _ => self.fallback(limit),
                }
            }
            Phase::Fallback => {
                let contexts = decoder.fallback(read_bytes(bytes)?, head)?;
                self.enrich(contexts, BTreeMap::new(), decoder.fields, maximum_job_pages)
            }
            Phase::Jobs(enrichment) => {
                let Route::Jobs { slot, run_id, page } = route else {
                    unreachable!()
                };
                let bytes = bytes
                    .as_deref()
                    .map_err(|error| job_read_error(run_id, error.clone()))?;
                let jobs = decoder
                    .jobs(bytes)
                    .map_err(|error| DetailError::WorkflowJobs {
                        run_id,
                        error: match error {
                            DetailError::Json(error) => WorkflowJobsError::Json(error),
                            DetailError::InvalidResponse(field) => {
                                WorkflowJobsError::InvalidResponse(field)
                            }
                            _ => unreachable!(),
                        },
                    })?;
                let next = enrichment
                    .accept_page(slot, page, jobs)
                    .map_err(|error| DetailError::WorkflowJobs { run_id, error })?;
                if enrichment.is_finished() {
                    let result = enrichment.finish();
                    self.confirm(result)
                } else {
                    next.map_or(Progress::Waiting, Progress::Send)
                }
            }
            Phase::Confirm(checks) => {
                decoder.confirm(read_bytes(bytes)?, head)?;
                Progress::Done(DetailResult::Checks(std::mem::take(checks)))
            }
            Phase::Comments => Progress::Done(decoder.comments(read_bytes(bytes)?, head)?),
        };
        Ok(progress)
    }

    fn fallback(&mut self, limit: usize) -> Progress {
        self.phase = Phase::Fallback;
        Progress::Send(Route::Fallback(limit))
    }

    fn enrich(
        &mut self,
        contexts: CheckContexts,
        metadata: BTreeMap<i64, WorkflowMetadata>,
        fields: &impl DetailFields,
        maximum_job_pages: usize,
    ) -> Progress {
        let mut enrichment = JobEnrichment::new(
            contexts,
            metadata,
            &self.reference.address,
            fields,
            maximum_job_pages,
        );
        if enrichment.is_finished() {
            return self.confirm(enrichment.finish());
        }
        let routes = enrichment.start();
        self.phase = Phase::Jobs(enrichment);
        Progress::SendMany(routes)
    }

    fn confirm(&mut self, checks: CheckDetails) -> Progress {
        self.phase = Phase::Confirm(checks);
        Progress::Send(Route::Confirm)
    }

    fn cancel_subscriptions<C: Clock, T: Transport>(&mut self, reads: &mut ReadCoordinator<C, T>) {
        for (subscription, _) in self.subscriptions.drain(..) {
            reads.cancel(subscription);
        }
    }

    fn finish<C: Clock, T: Transport>(
        mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: DetailId,
        result: Result<DetailResult, DetailError>,
    ) -> DetailTerminal {
        self.cancel_subscriptions(reads);
        DetailTerminal {
            id,
            scope: self.scope,
            reference: self.reference,
            result,
        }
    }
}

struct RestPair {
    verdict: Check,
    limit: usize,
    checks: Option<RestReply<CheckRuns>>,
    statuses: Option<RestReply<CommitStatuses>>,
}

type RestReply<T> = Result<Option<T>, DetailError>;

enum RestOutcome {
    Fallback,
    Contexts(CheckContexts),
}

impl RestPair {
    fn join(&mut self, head: &str) -> Result<Option<RestOutcome>, DetailError> {
        let Some(checks) = self.checks.take() else {
            return Ok(None);
        };
        let checks = checks?;
        let Some(statuses) = self.statuses.take() else {
            self.checks = Some(Ok(checks));
            return Ok(None);
        };
        let (Some(checks), Some(statuses)) = (checks, statuses?) else {
            return Ok(Some(RestOutcome::Fallback));
        };
        if statuses.sha != head || checks.runs.iter().any(|run| run.head != head) {
            return Ok(Some(RestOutcome::Fallback));
        }
        if checks.runs.is_empty() && statuses.checks.is_empty() && self.verdict != Check::None {
            return Ok(Some(RestOutcome::Fallback));
        }
        let covered = |total: Option<i64>, loaded: usize| {
            loaded <= self.limit && i64::try_from(loaded).ok() == total && total.is_some()
        };
        Ok(Some(RestOutcome::Contexts(CheckContexts {
            is_complete: covered(checks.total_count, checks.runs.len())
                && covered(statuses.total_count, statuses.checks.len()),
            runs: checks
                .runs
                .into_iter()
                .take(self.limit)
                .map(|run| run.context)
                .collect(),
            statuses: statuses.checks.into_iter().take(self.limit).collect(),
        })))
    }
}

fn job_read_error(run_id: i64, error: ReadError) -> DetailError {
    match error {
        ReadError::Cancelled => DetailError::Read(error),
        error => DetailError::WorkflowJobs {
            run_id,
            error: WorkflowJobsError::Read(error),
        },
    }
}

fn read_bytes(bytes: &Result<Arc<[u8]>, ReadError>) -> Result<&[u8], DetailError> {
    bytes
        .as_deref()
        .map_err(|error| DetailError::Read(error.clone()))
}

fn rest_reply<T>(
    bytes: &Result<Arc<[u8]>, ReadError>,
    decode: impl FnOnce(&[u8]) -> Result<T, DetailError>,
) -> RestReply<T> {
    if matches!(bytes, Err(ReadError::HttpStatus(403 | 404 | 405 | 501))) {
        return Ok(None);
    }
    decode(read_bytes(bytes)?).map(Some)
}
