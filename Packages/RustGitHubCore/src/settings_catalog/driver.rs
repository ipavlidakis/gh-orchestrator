//! Serial orchestration of Settings reads through the shared read coordinator.

use super::response::{FieldConversions, ResponseDecoder, ResponseError};
use super::{
    CatalogCollation, CatalogError, CatalogId, CatalogOperation, CatalogProgress, CatalogRequest,
    CatalogRequestId, CatalogResult, Repository, SettingsCatalog, Step,
};
use crate::reads::{
    Clock, Completion, Origin, Partition, ReadCoordinator, ReadError, ReadRequest, ReadScope,
    SessionIdentity, Subscription, Transport,
};
use crate::settings_insights::jobs::{JobCache, JobLoader, JobRequest};
use crate::settings_insights::runs::{InsightsReadError, RunLoader};
use crate::settings_insights::{Dashboard, DateInterval};
use std::collections::BTreeMap;
use std::time::SystemTime;

const MAXIMUM_WORKFLOW_RUNS: usize = 1_000;
const MAXIMUM_JOB_PAGES: usize = 10;

/// Mechanical platform services for decoded values, display names and the
/// reporting calendar. The driver owns operation admission and result policy.
pub trait SettingsPlatform: CatalogCollation + FieldConversions {
    /// Resolve a completion day in the reporting calendar.
    fn day_start(&self, time: SystemTime) -> SystemTime;
    /// Use the platform's case-insensitive comparison for job selection.
    fn equal_job_names(&self, left: &str, right: &str) -> bool;
}

/// Parsed endpoint parts and the bounded decoded response size for Settings.
pub struct SettingsEndpoints {
    pub rest_origin: Origin,
    pub rest_base_path: String,
    pub graphql_origin: Origin,
    pub graphql_target: String,
    pub maximum_response_bytes: usize,
}

/// A catalog or Insights selection already resolved by the Settings caller.
pub enum SettingsOperation {
    Catalog(CatalogOperation),
    Insights {
        repository: Repository,
        workflow_id: i64,
        job_name: Option<String>,
        /// Resolve this interval using the same calendar as `day_start`.
        interval: DateInterval,
    },
}

impl SettingsOperation {
    fn repository(&self) -> Option<&Repository> {
        match self {
            Self::Catalog(
                CatalogOperation::Repository(repository)
                | CatalogOperation::Workflows(repository)
                | CatalogOperation::JobNames { repository, .. },
            )
            | Self::Insights { repository, .. } => Some(repository),
            Self::Catalog(_) => None,
        }
    }
}

/// Identifies a logical caller for this driver instance.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SettingsId(u64);

#[derive(Debug, PartialEq)]
pub enum SettingsResult {
    Catalog(CatalogResult),
    Insights(Dashboard),
}

#[derive(Debug, Eq, PartialEq)]
pub enum SettingsError {
    Unauthenticated,
    ScopeMismatch,
    Read(ReadError),
    Catalog(CatalogError),
    Insights(InsightsReadError),
    Response(ResponseError),
}

/// The one terminal result for a staged operation. Route it to the original
/// caller, including cancellation after its scope retires. Recheck that scope
/// and caller lifetime before publishing successful data after a serial turn.
#[derive(Debug, PartialEq)]
pub struct SettingsTerminal {
    pub id: SettingsId,
    pub scope: ReadScope,
    pub result: Result<SettingsResult, SettingsError>,
}

/// Serial owner of the Settings operation states and subscriber correlations.
/// Use it with one shared read coordinator. The host owns credential setup,
/// transport attempt callbacks and timers, plus routing terminals by ID.
pub struct SettingsDriver {
    endpoints: SettingsEndpoints,
    auth: Option<Authenticated>,
    job_cache: Option<JobCache>,
    catalog: SettingsCatalog,
    operations: BTreeMap<SettingsId, Operation>,
    next_id: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Authenticated {
    scope: ReadScope,
    session: SessionIdentity,
}

impl SettingsDriver {
    pub fn new(endpoints: SettingsEndpoints) -> Self {
        let catalog =
            SettingsCatalog::new(endpoints.rest_origin.clone(), &endpoints.rest_base_path);
        Self {
            endpoints,
            auth: None,
            job_cache: None,
            catalog,
            operations: BTreeMap::new(),
            next_id: 0,
        }
    }

    /// Synchronize after a coordinator credential or generation change.
    /// The coordinator owns both the active scope and retained cache identity.
    /// Equivalent reconnects retain completed jobs. Retired logical operations
    /// each return a cancellation terminal.
    pub fn synchronize<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
    ) -> Vec<SettingsTerminal> {
        let session = reads.retained_authenticated_identity();
        let next = reads
            .scope(Partition::Authenticated)
            .zip(session)
            .map(|(scope, session)| Authenticated { scope, session });
        if self.job_cache.as_ref().map(JobCache::session) != session {
            self.job_cache = session.map(JobCache::new);
        }
        if self.auth == next {
            return Vec::new();
        }
        let ids: Vec<_> = self.operations.keys().copied().collect();
        let terminals = ids
            .into_iter()
            .filter_map(|id| self.cancel(reads, id))
            .collect();
        self.auth = next;
        self.catalog.set_scope(next.map(|auth| auth.scope));
        terminals
    }

    /// Pin a logical operation to its caller's current authenticated scope.
    /// Queuing is side-effect-free with respect to the read coordinator.
    pub fn queue(
        &mut self,
        scope: ReadScope,
        operation: SettingsOperation,
    ) -> Result<SettingsId, SettingsError> {
        let auth = self.auth.ok_or(SettingsError::Unauthenticated)?;
        if auth.scope != scope {
            return Err(SettingsError::ScopeMismatch);
        }
        let id = SettingsId(self.next_id);
        self.next_id += 1;
        let context = Context {
            auth,
            repository: operation.repository().cloned(),
            catalog: None,
            subscriptions: Vec::new(),
        };
        self.operations.insert(
            id,
            Operation {
                context,
                phase: Phase::Queued(operation),
            },
        );
        Ok(id)
    }

    /// Start a queued operation. Duplicate admission and retired IDs are no-ops.
    pub fn admit<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: SettingsId,
        platform: &impl SettingsPlatform,
    ) -> Option<SettingsTerminal> {
        if !matches!(self.operations.get(&id)?.phase, Phase::Queued(_)) {
            return None;
        }
        let Operation {
            mut context,
            phase: Phase::Queued(operation),
        } = self.operations.remove(&id).unwrap()
        else {
            unreachable!()
        };
        let progress = if reads.is_current(context.auth.scope) {
            self.begin(&mut context, operation, platform)
        } else {
            Err(SettingsError::Read(ReadError::Cancelled))
        };
        self.continue_or_finish(reads, id, context, progress)
    }

    /// Route one actual coordinator completion. The host can also pass the
    /// borrowed completion to other feature drivers. Here, unknown subscribers
    /// and mismatched scopes are ignored. Retired responses never reach decode.
    pub fn complete<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        completion: &Completion,
        platform: &impl SettingsPlatform,
    ) -> Option<SettingsTerminal> {
        let (id, index) = self.issuer(completion)?;
        let Operation { mut context, phase } = self.operations.remove(&id).unwrap();
        let (_, route) = context.subscriptions.swap_remove(index);
        let progress = if reads.is_current(context.auth.scope) {
            completion
                .result
                .as_deref()
                .map_err(|error| SettingsError::Read(error.clone()))
                .and_then(|bytes| self.reply(&context, phase, route, bytes, platform))
        } else {
            Err(SettingsError::Read(ReadError::Cancelled))
        };
        self.continue_or_finish(reads, id, context, progress)
    }

    /// Identify the operation that issued this subscriber, for hosts that
    /// supply operation-specific calendar context to `complete`.
    pub fn operation_for(&self, completion: &Completion) -> Option<SettingsId> {
        self.issuer(completion).map(|(id, _)| id)
    }

    fn issuer(&self, completion: &Completion) -> Option<(SettingsId, usize)> {
        self.operations.iter().find_map(|(&id, operation)| {
            let context = &operation.context;
            if context.auth.scope != completion.scope {
                return None;
            }
            context
                .subscriptions
                .iter()
                .position(|(subscription, _)| *subscription == completion.subscription)
                .map(|index| (id, index))
        })
    }

    /// Cancel one caller and its coordinator subscribers. A shared wire attempt
    /// remains live while another subscriber owns it.
    pub fn cancel<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: SettingsId,
    ) -> Option<SettingsTerminal> {
        let operation = self.operations.remove(&id)?;
        Some(self.finish(
            reads,
            id,
            operation.context,
            Err(SettingsError::Read(ReadError::Cancelled)),
        ))
    }

    /// Retire the removed repository's queued and active operations. Discovery
    /// and other repositories have independent lifetimes.
    pub fn remove_repository<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        repository: &Repository,
    ) -> Vec<SettingsTerminal> {
        let ids: Vec<_> = self
            .operations
            .iter()
            .filter_map(|(&id, operation)| {
                operation
                    .context
                    .repository
                    .as_ref()
                    .filter(|candidate| {
                        candidate
                            .full_name()
                            .eq_ignore_ascii_case(repository.full_name())
                    })
                    .map(|_| id)
            })
            .collect();
        ids.into_iter()
            .filter_map(|id| self.cancel(reads, id))
            .collect()
    }

    fn begin(
        &mut self,
        context: &mut Context,
        operation: SettingsOperation,
        platform: &impl SettingsPlatform,
    ) -> Result<Progress, SettingsError> {
        match operation {
            SettingsOperation::Catalog(operation) => {
                let request = self
                    .catalog
                    .start(operation)
                    .map_err(SettingsError::Catalog)?;
                context.catalog = Some(request.id.catalog());
                Ok(Progress::Pending(
                    Phase::Catalog,
                    vec![Planned::catalog(request)],
                ))
            }
            SettingsOperation::Insights {
                repository,
                workflow_id,
                job_name,
                interval,
            } => {
                let runs = RunLoader::new(
                    self.endpoints.rest_origin.clone(),
                    &self.endpoints.rest_base_path,
                    repository,
                    workflow_id,
                    interval,
                    MAXIMUM_WORKFLOW_RUNS,
                    context.auth.session,
                )
                .map_err(SettingsError::Insights)?;
                self.runs_progress(runs, job_name, platform)
            }
        }
    }

    fn reply(
        &mut self,
        context: &Context,
        phase: Phase,
        route: Route,
        bytes: &[u8],
        platform: &impl SettingsPlatform,
    ) -> Result<Progress, SettingsError> {
        let decoder = ResponseDecoder::new(self.endpoints.maximum_response_bytes, platform);
        match (phase, route) {
            (Phase::Catalog, Route::Catalog(id)) => {
                match self.catalog.complete_raw(
                    context.auth.scope,
                    id,
                    Ok(bytes),
                    &decoder,
                    platform,
                ) {
                    CatalogProgress::Pending(next) => Ok(Progress::Pending(
                        Phase::Catalog,
                        next.into_iter().map(Planned::catalog).collect(),
                    )),
                    CatalogProgress::Finished(result) => result
                        .map(|value| Progress::Finished(SettingsResult::Catalog(value)))
                        .map_err(SettingsError::Catalog),
                    CatalogProgress::Ignored => Err(SettingsError::Read(ReadError::Cancelled)),
                }
            }
            (Phase::Runs(mut loader, job_name), Route::Runs(page)) => {
                loader
                    .accept_raw(context.auth.session, page, bytes, &decoder)
                    .map_err(SettingsError::Response)?;
                self.runs_progress(loader, job_name, platform)
            }
            (Phase::Jobs(mut loader), Route::Batch(batch)) => {
                loader
                    .accept_raw_batch(batch, bytes, self.job_cache.as_mut().unwrap(), &decoder)
                    .map_err(SettingsError::Response)?;
                Ok(self.jobs_progress(loader, platform))
            }
            (Phase::Jobs(mut loader), Route::RestJobs { run_index, page }) => {
                loader
                    .accept_raw_rest(
                        run_index,
                        page,
                        bytes,
                        self.job_cache.as_mut().unwrap(),
                        &decoder,
                    )
                    .map_err(SettingsError::Response)?;
                Ok(self.jobs_progress(loader, platform))
            }
            _ => unreachable!("pending subscribers belong to their issuing Settings stage"),
        }
    }

    fn runs_progress(
        &self,
        mut loader: RunLoader,
        job_name: Option<String>,
        platform: &impl SettingsPlatform,
    ) -> Result<Progress, SettingsError> {
        if !loader.is_finished() {
            let pending = loader
                .requests()
                .into_iter()
                .map(|request| Planned {
                    route: Route::Runs(request.page),
                    read: request.read,
                })
                .collect();
            return Ok(Progress::Pending(Phase::Runs(loader, job_name), pending));
        }
        let runs = loader.finish().unwrap();
        let jobs = JobLoader::new(
            &runs,
            job_name.as_deref(),
            MAXIMUM_JOB_PAGES,
            self.job_cache.as_ref().unwrap(),
        )
        .map_err(SettingsError::Insights)?;
        Ok(match jobs {
            Some(jobs) => self.jobs_progress(jobs, platform),
            None => Progress::Finished(SettingsResult::Insights(
                runs.dashboard(|time| platform.day_start(time)),
            )),
        })
    }

    fn jobs_progress(&self, mut loader: JobLoader, platform: &impl SettingsPlatform) -> Progress {
        if loader.is_finished() {
            let dashboard = loader
                .finish(
                    |left, right| platform.equal_job_names(left, right),
                    |time| platform.day_start(time),
                )
                .unwrap();
            return Progress::Finished(SettingsResult::Insights(dashboard));
        }
        let pending = loader
            .requests()
            .into_iter()
            .map(|request| match request {
                JobRequest::GraphQl(batch) => Planned {
                    route: Route::Batch(batch.batch),
                    read: batch.request(
                        self.endpoints.graphql_origin.clone(),
                        &self.endpoints.graphql_target,
                    ),
                },
                JobRequest::Rest(request) => Planned {
                    route: Route::RestJobs {
                        run_index: request.run_index,
                        page: request.page,
                    },
                    read: request.read,
                },
            })
            .collect();
        Progress::Pending(Phase::Jobs(loader), pending)
    }

    fn continue_or_finish<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: SettingsId,
        mut context: Context,
        progress: Result<Progress, SettingsError>,
    ) -> Option<SettingsTerminal> {
        match progress {
            Ok(Progress::Pending(phase, planned)) => {
                for request in planned {
                    let read = match request.route {
                        // One repository fits the transport's ordinary limit.
                        Route::Catalog(id) if id.step == Step::Repository => request.read,
                        _ => request
                            .read
                            .with_maximum_response_bytes(self.endpoints.maximum_response_bytes),
                    };
                    match reads.subscribe(context.auth.scope, read) {
                        Ok(subscription) => {
                            context.subscriptions.push((subscription, request.route))
                        }
                        Err(error) => {
                            return Some(self.finish(
                                reads,
                                id,
                                context,
                                Err(SettingsError::Read(error)),
                            ));
                        }
                    }
                }
                self.operations.insert(id, Operation { context, phase });
                None
            }
            Ok(Progress::Finished(result)) => Some(self.finish(reads, id, context, Ok(result))),
            Err(error) => Some(self.finish(reads, id, context, Err(error))),
        }
    }

    fn finish<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: SettingsId,
        context: Context,
        result: Result<SettingsResult, SettingsError>,
    ) -> SettingsTerminal {
        if let Some(catalog) = context.catalog {
            self.catalog.cancel(catalog);
        }
        for (subscription, _) in context.subscriptions {
            reads.cancel(subscription);
        }
        SettingsTerminal {
            id,
            scope: context.auth.scope,
            result,
        }
    }
}

struct Operation {
    context: Context,
    phase: Phase,
}

struct Context {
    auth: Authenticated,
    repository: Option<Repository>,
    catalog: Option<CatalogId>,
    subscriptions: Vec<(Subscription, Route)>,
}

enum Phase {
    Queued(SettingsOperation),
    Catalog,
    Runs(RunLoader, Option<String>),
    Jobs(JobLoader),
}

enum Progress {
    Pending(Phase, Vec<Planned>),
    Finished(SettingsResult),
}

enum Route {
    Catalog(CatalogRequestId),
    Runs(usize),
    Batch(usize),
    RestJobs { run_index: usize, page: usize },
}

struct Planned {
    read: ReadRequest,
    route: Route,
}

impl Planned {
    fn catalog(request: CatalogRequest) -> Self {
        Self {
            read: request.read,
            route: Route::Catalog(request.id),
        }
    }
}
