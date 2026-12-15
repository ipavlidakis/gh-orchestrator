//! Direct Actions diagnostics and read-only job listing for a current attempt.

pub mod logs;
mod origin;
mod response;

pub use origin::{
    ActionsOrigin, ActionsScopes, ViewerActionsAuthority, ViewerActionsOrigin,
    ViewerActionsRevision,
};

use super::actions::JobPage;
use super::response::Decoder;
use super::{DetailEndpoints, DetailError, DetailFields, WorkflowJob};
use crate::dashboard::DashboardAddress;
use crate::reads::{
    Clock, Completion, ReadCoordinator, ReadError, ReadRequest, ReadScope, Subscription, Transport,
};
use origin::Pin;
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, SystemTime};

const RETRY_WINDOW: Duration = Duration::from_secs(30 * 24 * 60 * 60);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionsTarget {
    Run(i64),
    Job { id: i64, run_id: Option<i64> },
}

/// A direct details read or a current-attempt job read. Supply
/// `expected_attempt` when refreshing a previously displayed attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionsRead {
    Details(ActionsTarget),
    CurrentAttemptJobs {
        run_id: i64,
        expected_attempt: Option<i64>,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub struct ActionsRunDetails {
    pub id: i64,
    pub attempt: i64,
    pub created_at: SystemTime,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
}

impl ActionsRunDetails {
    /// Evaluate the display limit using the host's wall clock.
    pub fn retry_limit_reached(&self, now: SystemTime) -> bool {
        self.attempt > 50
            || now
                .duration_since(self.created_at)
                .is_ok_and(|age| age > RETRY_WINDOW)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ActionsJobDetails {
    pub id: i64,
    pub run_id: i64,
    pub attempt: Option<i64>,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
}

/// Verified read data. Permission is a snapshot for display and never
/// authorizes a later command.
#[derive(Debug, Eq, PartialEq)]
pub enum ActionsReadResult {
    Details {
        run: ActionsRunDetails,
        job: Option<ActionsJobDetails>,
        viewer_can_retry: bool,
    },
    CurrentAttemptJobs {
        run: ActionsRunDetails,
        jobs: Vec<WorkflowJob>,
        viewer_can_retry: bool,
    },
}

#[derive(Debug, Eq, PartialEq)]
pub enum ActionsReadError {
    StaleGeneration,
    ExpiredReference,
    StaleReference,
    ChangedSession,
    PermissionDenied,
    ResourceUnavailable(u16),
    UnsupportedCheck,
    RunChanged,
    AttemptChanged { expected: i64, actual: i64 },
    IncompleteAttemptJobs,
    PageLimit,
    Detail(DetailError),
}

impl From<DetailError> for ActionsReadError {
    fn from(error: DetailError) -> Self {
        Self::Detail(error)
    }
}

impl From<ReadError> for ActionsReadError {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::HttpStatus(403) => Self::PermissionDenied,
            ReadError::HttpStatus(status @ (404 | 410)) => Self::ResourceUnavailable(status),
            other => Self::Detail(DetailError::Read(other)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ActionsReadId(u64);

/// Route this result to its original owner. For deferred publication, first
/// check the original caller is active and call `revalidate`.
#[derive(Debug, Eq, PartialEq)]
pub struct ActionsReadTerminal {
    pub id: ActionsReadId,
    pub origin: ActionsOrigin,
    pub scope: ReadScope,
    pub result: Result<ActionsReadResult, ActionsReadError>,
    job_log: Option<logs::JobLogSelection>,
}

impl ActionsReadTerminal {
    /// The lazy log selection for an admitted, completed job.
    pub fn job_log_selection(&self) -> Option<&logs::JobLogSelection> {
        self.job_log.as_ref()
    }

    /// Recheck the local reference authority and physical read lease after a
    /// host suspension. This performs no HTTP.
    pub fn revalidate<C: Clock, T: Transport>(
        &self,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<(), ActionsReadError> {
        self.origin.revalidate(
            &Pin {
                scope: self.scope,
                head: match &self.origin {
                    ActionsOrigin::Dashboard(reference) => reference.head.clone(),
                    ActionsOrigin::Viewer(reference) => reference.head.to_ascii_lowercase(),
                },
            },
            reads,
            authorities,
        )
    }
}

/// Serial owner of direct Actions reads. Borrow the runtime's existing
/// coordinator for every wire effect and route its completions back here.
pub struct ActionsReads {
    endpoints: DetailEndpoints,
    next_id: u64,
    pending: BTreeMap<ActionsReadId, Pending>,
    log_issuer: logs::Issuer,
}

impl ActionsReads {
    pub fn new(endpoints: DetailEndpoints) -> Self {
        Self {
            endpoints,
            next_id: 0,
            pending: BTreeMap::new(),
            log_issuer: logs::Issuer::default(),
        }
    }

    /// Begin the separately requested log for this client's completed job.
    /// Use the original job selection even after the workflow advances.
    pub fn start_job_log<C: Clock, T: Transport>(
        &self,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
        selection: &logs::JobLogSelection,
    ) -> Result<logs::JobLogRead, logs::JobLogError> {
        logs::JobLogRead::start(
            selection,
            &self.log_issuer,
            &self.endpoints.rest_origin,
            &self.endpoints.rest_base_path,
            reads,
            authorities,
        )
    }

    /// Begin a log using a separately configured logical HTTPS API origin.
    /// The caller must enforce the selected effect's origin at transport admission.
    pub fn start_job_log_with_api_origin<C: Clock, T: Transport>(
        &self,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
        selection: &logs::JobLogSelection,
        api_origin: &crate::reads::Origin,
    ) -> Result<logs::JobLogRead, logs::JobLogError> {
        logs::JobLogRead::start(
            selection,
            &self.log_issuer,
            api_origin,
            &self.endpoints.rest_base_path,
            reads,
            authorities,
        )
    }

    /// Resolve a live occurrence locally before admitting the first read.
    pub fn start<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
        origin: ActionsOrigin,
        read: ActionsRead,
    ) -> Result<ActionsReadId, ActionsReadError> {
        let pin = origin.resolve(reads, authorities)?;
        let phase = match read {
            ActionsRead::Details(ActionsTarget::Job { id, run_id }) if id > 0 => {
                Phase::Job { id, run_id }
            }
            ActionsRead::Details(ActionsTarget::Run(id)) if id > 0 => Phase::Run {
                id,
                purpose: RunPurpose::Details(None),
            },
            ActionsRead::CurrentAttemptJobs {
                run_id,
                expected_attempt,
            } if run_id > 0 && expected_attempt.is_none_or(|attempt| attempt > 0) => Phase::Run {
                id: run_id,
                purpose: RunPurpose::CurrentJobs { expected_attempt },
            },
            _ => return Err(ActionsReadError::UnsupportedCheck),
        };
        let subscription = self.subscribe(reads, &origin, &pin, &phase)?;
        let id = ActionsReadId(self.next_id);
        self.next_id += 1;
        self.pending.insert(
            id,
            Pending {
                origin,
                pin,
                phase,
                subscription,
            },
        );
        Ok(id)
    }

    /// Apply one matching completion, rechecking origin and scope before
    /// decoding, any follow-on admission, or returning a terminal.
    pub fn complete<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
        completed: &Completion,
        fields: &impl DetailFields,
    ) -> Option<ActionsReadTerminal> {
        let id = self.pending.iter().find_map(|(&id, pending)| {
            (pending.subscription == completed.subscription && pending.pin.scope == completed.scope)
                .then_some(id)
        })?;
        let Pending {
            origin, pin, phase, ..
        } = self.pending.remove(&id).unwrap();
        let decoder = Decoder {
            fields,
            max_bytes: self.endpoints.maximum_response_bytes,
        };
        let progress = origin.revalidate(&pin, reads, authorities).and_then(|_| {
            let bytes = completed.result.as_deref().map_err(|error| error.clone())?;
            phase.advance(&decoder, &pin.head, bytes, self.endpoints.maximum_job_pages)
        });
        let result = match progress {
            Ok(Progress::Continue(phase)) => match self.subscribe(reads, &origin, &pin, &phase) {
                Ok(subscription) => {
                    self.pending.insert(
                        id,
                        Pending {
                            origin,
                            pin,
                            phase,
                            subscription,
                        },
                    );
                    return None;
                }
                Err(error) => Err(error),
            },
            Ok(Progress::Done(result)) => Ok(result),
            Err(error) => Err(error),
        };
        let job_log = result.as_ref().ok().and_then(|result| {
            logs::JobLogSelection::issue(&self.log_issuer, &origin, &pin, result)
        });
        Some(ActionsReadTerminal {
            id,
            origin,
            scope: pin.scope,
            result,
            job_log,
        })
    }

    /// Cancel only the selected logical caller.
    pub fn cancel<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
        id: ActionsReadId,
    ) -> Option<ActionsReadTerminal> {
        let pending = self.pending.remove(&id)?;
        reads.cancel(pending.subscription);
        Some(ActionsReadTerminal {
            id,
            origin: pending.origin,
            scope: pending.pin.scope,
            result: Err(ReadError::Cancelled.into()),
            job_log: None,
        })
    }

    fn subscribe<C: Clock, T: Transport>(
        &self,
        reads: &mut ReadCoordinator<C, T>,
        origin: &ActionsOrigin,
        pin: &Pin,
        phase: &Phase,
    ) -> Result<Subscription, ActionsReadError> {
        let request = phase.request(&self.endpoints, origin.address());
        Ok(reads.subscribe(pin.scope, request)?)
    }
}

struct Pending {
    origin: ActionsOrigin,
    pin: Pin,
    phase: Phase,
    subscription: Subscription,
}

enum RunPurpose {
    Details(Option<ActionsJobDetails>),
    CurrentJobs { expected_attempt: Option<i64> },
}

enum AccessPurpose {
    Details(Option<ActionsJobDetails>),
    CurrentJobs(Vec<WorkflowJob>),
}

enum Phase {
    Job {
        id: i64,
        run_id: Option<i64>,
    },
    Run {
        id: i64,
        purpose: RunPurpose,
    },
    Jobs {
        run: ActionsRunDetails,
        pager: AttemptPager,
    },
    Access {
        run: ActionsRunDetails,
        purpose: AccessPurpose,
    },
    Confirm {
        run: ActionsRunDetails,
        jobs: Vec<WorkflowJob>,
        viewer_can_retry: bool,
    },
}

enum Progress {
    Continue(Phase),
    Done(ActionsReadResult),
}

impl Phase {
    fn request(&self, endpoints: &DetailEndpoints, address: &DashboardAddress) -> ReadRequest {
        match self {
            Self::Job { id, .. } => {
                endpoints.repository_read(address, format!("/actions/jobs/{id}"), "actionsCheckJob")
            }
            Self::Run { id, .. } => {
                endpoints.repository_read(address, format!("/actions/runs/{id}"), "actionsCheckRun")
            }
            Self::Jobs { run, pager } => {
                endpoints.repository_read(address, pager.path(run), "listWorkflowRunJobs")
            }
            Self::Access { purpose, .. } => endpoints.pull_request_query(
                address,
                match purpose {
                    AccessPurpose::Details(_) => "actionsCheckAccess",
                    AccessPurpose::CurrentJobs(_) => "confirmActionsRetryAccess",
                },
                "headRefOid repository { viewerPermission }",
            ),
            Self::Confirm { run, .. } => endpoints.repository_read(
                address,
                format!("/actions/runs/{}", run.id),
                "confirmActionsRetryRun",
            ),
        }
    }

    fn advance(
        self,
        decoder: &Decoder<'_, impl DetailFields>,
        head: &str,
        bytes: &[u8],
        maximum_pages: usize,
    ) -> Result<Progress, ActionsReadError> {
        let progress = match self {
            Self::Job { id, run_id } => {
                let job = decoder.direct_job(bytes)?;
                if job.value.id != id
                    || job.value.run_id <= 0
                    || run_id.is_some_and(|expected| expected != job.value.run_id)
                    || !job.head.eq_ignore_ascii_case(head)
                {
                    return Err(ActionsReadError::UnsupportedCheck);
                }
                Phase::Run {
                    id: job.value.run_id,
                    purpose: RunPurpose::Details(Some(job.value)),
                }
            }
            Self::Run { id, purpose } => {
                let run = decoder.direct_run(bytes)?;
                let valid = run.value.id == id
                    && run.head.eq_ignore_ascii_case(head)
                    && run.value.attempt > 0;
                match purpose {
                    RunPurpose::Details(job) => {
                        if !valid
                            || job
                                .as_ref()
                                .and_then(|job| job.attempt)
                                .is_some_and(|attempt| !(1..=run.value.attempt).contains(&attempt))
                        {
                            return Err(ActionsReadError::UnsupportedCheck);
                        }
                        Phase::Access {
                            run: run.value,
                            purpose: AccessPurpose::Details(job),
                        }
                    }
                    RunPurpose::CurrentJobs { expected_attempt } => {
                        if !valid {
                            return Err(ActionsReadError::RunChanged);
                        }
                        require_attempt(expected_attempt, run.value.attempt)?;
                        Phase::Jobs {
                            run: run.value,
                            pager: AttemptPager::new(maximum_pages),
                        }
                    }
                }
            }
            Self::Jobs { run, mut pager } => {
                if pager.accept(decoder.jobs(bytes)?)? {
                    Phase::Access {
                        run,
                        purpose: AccessPurpose::CurrentJobs(pager.jobs),
                    }
                } else {
                    Phase::Jobs { run, pager }
                }
            }
            Self::Access { run, purpose } => {
                let viewer_can_retry = decoder.actions_access(bytes, head)?;
                match purpose {
                    AccessPurpose::Details(job) => {
                        return Ok(Progress::Done(ActionsReadResult::Details {
                            run,
                            job,
                            viewer_can_retry,
                        }));
                    }
                    AccessPurpose::CurrentJobs(jobs) => Phase::Confirm {
                        run,
                        jobs,
                        viewer_can_retry,
                    },
                }
            }
            Self::Confirm {
                run,
                jobs,
                viewer_can_retry,
            } => {
                let current = decoder.direct_run(bytes)?;
                if current.value.id != run.id
                    || !current.head.eq_ignore_ascii_case(head)
                    || current.value.attempt <= 0
                {
                    return Err(ActionsReadError::RunChanged);
                }
                require_attempt(Some(run.attempt), current.value.attempt)?;
                return Ok(Progress::Done(ActionsReadResult::CurrentAttemptJobs {
                    run: current.value,
                    jobs,
                    viewer_can_retry,
                }));
            }
        };
        Ok(Progress::Continue(progress))
    }
}

fn require_attempt(expected: Option<i64>, actual: i64) -> Result<(), ActionsReadError> {
    match expected {
        Some(expected) if expected != actual => {
            Err(ActionsReadError::AttemptChanged { expected, actual })
        }
        _ => Ok(()),
    }
}

struct AttemptPager {
    page: usize,
    maximum_pages: usize,
    expected_total: Option<usize>,
    jobs: Vec<WorkflowJob>,
    seen: HashSet<i64>,
}

impl AttemptPager {
    fn new(maximum_pages: usize) -> Self {
        Self {
            page: 1,
            maximum_pages: maximum_pages.max(1),
            expected_total: None,
            jobs: Vec::new(),
            seen: HashSet::new(),
        }
    }

    fn path(&self, run: &ActionsRunDetails) -> String {
        let base = format!("/actions/runs/{}/attempts/{}/jobs", run.id, run.attempt);
        if self.page == 1 {
            base
        } else {
            format!("{base}?page={}", self.page)
        }
    }

    fn accept(&mut self, response: JobPage) -> Result<bool, ActionsReadError> {
        let total = response
            .total_count
            .and_then(|total| usize::try_from(total).ok())
            .ok_or(ActionsReadError::IncompleteAttemptJobs)?;
        if self
            .expected_total
            .is_some_and(|expected| expected != total)
            || response.jobs.len() > total.saturating_sub(self.jobs.len())
            || response.jobs.iter().any(|job| !self.seen.insert(job.id))
        {
            return Err(ActionsReadError::IncompleteAttemptJobs);
        }
        if self.jobs.len() + response.jobs.len() == total {
            self.jobs.extend(response.jobs);
            return Ok(true);
        }
        if response.jobs.is_empty() {
            return Err(ActionsReadError::IncompleteAttemptJobs);
        }
        if self.page >= self.maximum_pages {
            return Err(ActionsReadError::PageLimit);
        }
        self.jobs.extend(response.jobs);
        self.expected_total = Some(total);
        self.page += 1;
        Ok(false)
    }
}
