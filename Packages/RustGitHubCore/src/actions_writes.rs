//! Commands for the original dashboard job and Actions diagnostics selections.

mod effects;
mod receipts;

use crate::dashboard::{DashboardAddress, DashboardGeneration, DashboardReference};
use crate::dashboard_details::attempts::{ActionsOrigin, ActionsReadError};
use crate::reads::{Partition, ReadScope};
use receipts::{Receipt, Receipts, Ticket};
use std::time::SystemTime;

pub use effects::{
    RetryAccepted, RetryAccess, RetryEffect, RetryEffectId, RetryEffectRequest,
    RetryEffectResponse, RetryPost, RetryRun, RunRead,
};

/// A v2 write and its matching confirmation use the exact same original target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RetryTarget {
    DashboardJob {
        reference: DashboardReference,
        run_id: i64,
        job_id: i64,
    },
    FailedJobs {
        selection: u128,
        address: DashboardAddress,
    },
}

/// The immutable presentation behind an issued failed-jobs selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayedRun {
    pub id: i64,
    pub attempt: i64,
    pub failed: bool,
    pub retry_limit_reached: bool,
    pub viewer_can_retry: bool,
}

/// Local resolution of the original occurrence and its current authenticated lease.
pub struct ResolvedRetry {
    pub origin: ActionsOrigin,
    pub scope: ReadScope,
    /// Present only for an issued Actions diagnostics selection.
    pub displayed_run: Option<DisplayedRun>,
}

/// Resolve the full dashboard reference or opaque diagnostics selection locally.
/// Check the issuing incarnation, generation, PR, head, and origin ownership.
/// Return the live physical lease from the existing authenticated coordinator.
/// For a diagnostics selection return its original, immutable presentation.
/// Reconciliation can use a new lease when the original occurrence still resolves.
pub trait RetryAuthority {
    fn resolve(&self, target: &RetryTarget) -> Result<ResolvedRetry, RetryError>;
}

#[derive(Debug, Eq, PartialEq)]
pub enum RetryError {
    AlreadySubmitted,
    CapacityExceeded,
    RetryInProgress,
    ExpiredReference,
    ChangedSession,
    Cancelled,
    UnsupportedCheck,
    ChangedHead,
    RunChanged,
    RetryLimitReached,
    RetryNotPermitted,
    SignedOut,
    Read(ActionsReadError),
    PostStatus(u16),
    RateLimited(crate::reads::RateLimit),
    Uncertain { command: u128 },
    UnexpectedEffectResponse,
}

#[derive(Debug)]
pub enum Confirmation {
    Confirmed(bool),
    Read(RetryEffect),
}

#[derive(Debug)]
pub enum RetryProgress {
    Effect(RetryEffect),
    Write(Result<RetryAccepted, RetryError>),
    Confirmation(Result<bool, RetryError>),
}

/// Serial owner of Actions write admission and upstream receipts for one service.
/// The host routes each returned effect once through the installed authenticated
/// adapter. Apply a successful write's invalidation before publishing its reply.
/// Keep this owner across a supported reconnect and retire its account or
/// configuration with the reference authority. A replacement has no receipts.
#[derive(Default)]
pub struct ActionsWrites {
    receipts: Receipts,
    next_effect: u64,
}

impl ActionsWrites {
    /// Resolve the original target, reserve the command identity, then start
    /// the preflight. Pass the original write ID from the protocol envelope.
    pub fn start(
        &mut self,
        authority: &impl RetryAuthority,
        command: u128,
        target: RetryTarget,
    ) -> Result<RetryEffect, RetryError> {
        let binding = Binding::resolve(authority, &target)?;
        let phase = self.receipts.begin(command, target, binding)?.phase()?;
        self.receipts.check_overlap(command)?;
        let entry = self.receipts.get_mut(command).unwrap();
        Ok(issue(&mut self.next_effect, command, entry, phase))
    }

    /// Resolve the original target again. An accepted receipt confirms without
    /// HTTP. Other retained receipts allow one observation, including when a
    /// client reconnects while the original POST is still being completed.
    pub fn confirm(
        &mut self,
        authority: &impl RetryAuthority,
        command: u128,
        target: &RetryTarget,
    ) -> Result<Confirmation, RetryError> {
        let binding = Binding::resolve(authority, target)?;
        let Some(entry) = self.receipts.get_mut(command) else {
            return Ok(Confirmation::Confirmed(false));
        };
        if !entry.matches(target, &binding) {
            return Ok(Confirmation::Confirmed(false));
        }
        if entry.accepted {
            return Ok(Confirmation::Confirmed(true));
        }
        if entry.checked || entry.run_id() <= 0 {
            return Ok(Confirmation::Confirmed(false));
        }
        entry.checked = true;
        let id = next_id(&mut self.next_effect, command);
        entry.observation = Some((Ticket::new(id), binding.scope));
        Ok(Confirmation::Read(RetryEffect::new(
            id,
            binding.scope,
            binding.origin.address(),
            RetryEffectRequest::GetRun {
                id: entry.run_id(),
                mode: RunRead::Confirmation,
            },
        )))
    }

    /// Claim one effect for dispatch. For a POST, call `mark_post_started`
    /// under the platform's physical lease gate when the task actually starts.
    pub fn admit(
        &mut self,
        authority: &impl RetryAuthority,
        id: RetryEffectId,
    ) -> Result<(), RetryError> {
        let entry = self
            .receipts
            .get_mut(id.command)
            .ok_or(RetryError::Cancelled)?;
        entry.check_effect(authority, id)?;
        entry.ticket(id).ok_or(RetryError::Cancelled)?.claim()
    }

    /// Record the one actual POST start. Call this in the same admission as
    /// the task's physical lease check and send. A cancelled task that never
    /// started must leave this marker unset. Never reissue a marked POST.
    pub fn mark_post_started(
        &mut self,
        authority: &impl RetryAuthority,
        id: RetryEffectId,
    ) -> Result<(), RetryError> {
        let entry = self
            .receipts
            .get_mut(id.command)
            .ok_or(RetryError::Cancelled)?;
        entry.check_effect(authority, id)?;
        entry.mark_post_started(id)
    }

    /// Revalidate a live effect after a suspension. The exact-attempt job
    /// pager uses this before admitting any subsequent page on the same lease.
    pub fn revalidate(
        &self,
        authority: &impl RetryAuthority,
        id: RetryEffectId,
    ) -> Result<(), RetryError> {
        self.receipts
            .get(id.command)
            .ok_or(RetryError::Cancelled)?
            .check_effect(authority, id)
    }

    /// End pending work whose adapter will no longer return a completion.
    /// A started POST yields uncertainty. A later confirmation still follows
    /// the receipt's normal observation rule if its scope remains valid.
    pub fn abandon(&mut self, id: RetryEffectId) -> Option<RetryProgress> {
        self.receipts.get_mut(id.command)?.abandon(id)
    }

    /// Apply one completion from the admitted adapter effect. The adapter may
    /// report cancellation as a typed read error. Duplicate and retired effect
    /// IDs are ignored. Acceptance records the POST response before IPC delivery.
    pub fn complete(
        &mut self,
        authority: &impl RetryAuthority,
        id: RetryEffectId,
        response: RetryEffectResponse,
        now: SystemTime,
    ) -> Option<RetryProgress> {
        let entry = self.receipts.get_mut(id.command)?;
        if let Some(scope) = entry.take_observation(id) {
            let result = entry.revalidate(authority, scope).and_then(|()| {
                let run = response.run()?;
                entry.check_identity(&run)?;
                Ok(entry.accepted)
            });
            return Some(RetryProgress::Confirmation(result));
        }
        let (ticket, phase) = entry.take_phase(id)?;
        if let Phase::Post(post) = phase {
            let result = if !ticket.post_started() {
                Err(RetryError::Cancelled)
            } else if entry.revalidate(authority, entry.binding.scope).is_err() {
                Err(RetryError::Uncertain {
                    command: id.command,
                })
            } else {
                response.post(post, id.command).map(|()| {
                    entry.accepted = true;
                    RetryAccepted::new(entry)
                })
            };
            return Some(RetryProgress::Write(result));
        }
        let result = entry
            .revalidate(authority, entry.binding.scope)
            .and_then(|()| {
                let next = entry.advance(phase, response, now)?;
                Ok(RetryProgress::Effect(issue(
                    &mut self.next_effect,
                    id.command,
                    entry,
                    next,
                )))
            });
        Some(result.unwrap_or_else(|error| RetryProgress::Write(Err(error))))
    }

    /// End pending effects and discard receipts when the logical scope retires.
    /// Settle their original callers with the returned terminals; late replies
    /// for the retired effects are ignored.
    pub fn retire(
        &mut self,
        matches: impl Fn(DashboardGeneration) -> bool,
    ) -> Vec<(RetryEffectId, RetryProgress)> {
        self.receipts.retire(matches)
    }
}

struct Binding {
    origin: ActionsOrigin,
    scope: ReadScope,
    displayed_run: Option<DisplayedRun>,
}

impl Binding {
    fn resolve(authority: &impl RetryAuthority, target: &RetryTarget) -> Result<Self, RetryError> {
        let ResolvedRetry {
            origin,
            scope,
            displayed_run,
        } = authority.resolve(target)?;
        if scope.partition() != Partition::Authenticated || scope.lease().is_none() {
            return Err(RetryError::ChangedSession);
        }
        let matches = match (target, &origin) {
            (RetryTarget::DashboardJob { reference, .. }, ActionsOrigin::Dashboard(resolved)) => {
                reference == resolved && displayed_run.is_none()
            }
            (RetryTarget::FailedJobs { address, .. }, _) => {
                address == origin.address() && displayed_run.is_some()
            }
            _ => false,
        };
        let address = origin.address();
        if !matches
            || address.number <= 0
            || !valid_component(&address.owner)
            || !valid_component(&address.repository)
            || !matches!(head(&origin).len(), 40 | 64)
            || !head(&origin).bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(RetryError::ExpiredReference);
        }
        Ok(Self {
            origin,
            scope,
            displayed_run,
        })
    }

    fn same_occurrence(&self, other: &Self) -> bool {
        self.origin == other.origin && self.displayed_run == other.displayed_run
    }

    fn generation(&self) -> DashboardGeneration {
        match &self.origin {
            ActionsOrigin::Dashboard(reference) => reference.generation,
            ActionsOrigin::Viewer(reference) => reference.generation,
        }
    }
}

fn valid_component(component: &str) -> bool {
    !matches!(component, "" | "." | "..")
        && component
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn head(origin: &ActionsOrigin) -> &str {
    match origin {
        ActionsOrigin::Dashboard(reference) => &reference.head,
        ActionsOrigin::Viewer(reference) => &reference.head,
    }
}

#[derive(Clone, Copy)]
enum Phase {
    InitialRun,
    OriginalJob { attempt: i64, job_id: i64 },
    Access { attempt: i64 },
    CurrentRun { attempt: i64 },
    Post(RetryPost),
}

fn next_id(next: &mut u64, command: u128) -> RetryEffectId {
    let id = RetryEffectId {
        command,
        sequence: *next,
    };
    *next += 1;
    id
}

fn issue(next: &mut u64, command: u128, entry: &mut Receipt, phase: Phase) -> RetryEffect {
    let id = next_id(next, command);
    let run_id = entry.run_id();
    let request = match phase {
        Phase::InitialRun => RetryEffectRequest::GetRun {
            id: run_id,
            mode: RunRead::Preflight,
        },
        Phase::OriginalJob { attempt, job_id } => RetryEffectRequest::CheckOriginalJob {
            run_id,
            attempt,
            job_id,
        },
        Phase::Access { .. } => RetryEffectRequest::RefreshAccess,
        Phase::CurrentRun { .. } => RetryEffectRequest::GetRun {
            id: run_id,
            mode: RunRead::Current,
        },
        Phase::Post(post) => RetryEffectRequest::Post(post),
    };
    entry.write = Some((Ticket::new(id), phase));
    RetryEffect::new(
        id,
        entry.binding.scope,
        entry.binding.origin.address(),
        request,
    )
}

impl Receipt {
    fn phase(&self) -> Result<Phase, RetryError> {
        match &self.target {
            RetryTarget::DashboardJob { run_id, job_id, .. } => {
                if *run_id <= 0 || *job_id <= 0 {
                    return Err(RetryError::UnsupportedCheck);
                }
                Ok(Phase::InitialRun)
            }
            RetryTarget::FailedJobs { .. } => {
                let display = self.binding.displayed_run.unwrap();
                if !display.failed || display.id <= 0 || display.attempt <= 0 {
                    return Err(RetryError::RunChanged);
                }
                if display.retry_limit_reached {
                    return Err(RetryError::RetryLimitReached);
                }
                if !display.viewer_can_retry {
                    return Err(RetryError::RetryNotPermitted);
                }
                Ok(Phase::Access {
                    attempt: display.attempt,
                })
            }
        }
    }

    fn advance(
        &self,
        phase: Phase,
        response: RetryEffectResponse,
        now: SystemTime,
    ) -> Result<Phase, RetryError> {
        match phase {
            Phase::InitialRun => {
                let run = response.run()?;
                self.check_identity(&run)?;
                if run.details.attempt <= 0 || run.details.status != "completed" {
                    return Err(RetryError::RunChanged);
                }
                if run.details.retry_limit_reached(now) {
                    return Err(RetryError::RetryLimitReached);
                }
                let RetryTarget::DashboardJob { job_id, .. } = self.target else {
                    unreachable!()
                };
                Ok(Phase::OriginalJob {
                    attempt: run.details.attempt,
                    job_id,
                })
            }
            Phase::OriginalJob { attempt, .. } => {
                if !response.original_job()? {
                    return Err(RetryError::RunChanged);
                }
                Ok(Phase::Access { attempt })
            }
            Phase::Access { attempt } => {
                let access = response.access()?;
                if !access
                    .head
                    .as_deref()
                    .is_some_and(|value| value.eq_ignore_ascii_case(head(&self.binding.origin)))
                {
                    return Err(RetryError::ChangedHead);
                }
                if !matches!(
                    access.permission.as_deref(),
                    Some("WRITE" | "MAINTAIN" | "ADMIN")
                ) {
                    return Err(RetryError::RetryNotPermitted);
                }
                Ok(Phase::CurrentRun { attempt })
            }
            Phase::CurrentRun { attempt } => {
                let run = response.run()?;
                self.check_identity(&run)?;
                if run.details.attempt != attempt || run.details.status != "completed" {
                    return Err(RetryError::RunChanged);
                }
                let post = match self.target {
                    RetryTarget::DashboardJob { job_id, .. } => RetryPost::Job(job_id),
                    RetryTarget::FailedJobs { .. } => {
                        if run.details.conclusion.as_deref() != Some("failure") {
                            return Err(RetryError::RunChanged);
                        }
                        if run.details.retry_limit_reached(now) {
                            return Err(RetryError::RetryLimitReached);
                        }
                        RetryPost::FailedJobs(run.details.id)
                    }
                };
                Ok(Phase::Post(post))
            }
            Phase::Post(_) => unreachable!(),
        }
    }

    fn check_identity(&self, run: &RetryRun) -> Result<(), RetryError> {
        if run.details.id == self.run_id()
            && run.head.eq_ignore_ascii_case(head(&self.binding.origin))
        {
            Ok(())
        } else {
            Err(RetryError::RunChanged)
        }
    }
}
