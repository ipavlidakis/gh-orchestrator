//! Notification polling through the shared authenticated read coordinator.

mod repository;
mod request;
mod response;

use super::{Snapshot, Trigger};
use crate::reads::{
    Clock, Completion, Origin, Partition, ReadCoordinator, ReadError, ReadScope, Subscription,
    Transport,
};
use crate::settings_catalog::Repository;
use repository::{RepositoryRead, Step};
use response::Decoder;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

const MAX_ACTIVE_REPOSITORIES: usize = 4;

/// A GitHub read signal. Both review verdict triggers share the same signal.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Signal {
    PullRequests,
    Reviews,
    UnresolvedComments,
    WorkflowRuns,
    WorkflowJobs,
}

impl From<Trigger> for Signal {
    fn from(trigger: Trigger) -> Self {
        match trigger {
            Trigger::PullRequestCreated => Self::PullRequests,
            Trigger::Approval | Trigger::ChangesRequested => Self::Reviews,
            Trigger::NewUnresolvedReviewComment => Self::UnresolvedComments,
            Trigger::WorkflowRunCompleted => Self::WorkflowRuns,
            Trigger::WorkflowJobCompleted => Self::WorkflowJobs,
        }
    }
}

/// The comparison quality of a requested repository signal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coverage {
    Complete,
    Partial,
    Denied,
}

/// One enabled observed repository, with the original spelling and trigger selections.
/// Keep canonical workflow and job name comparison keys in the corresponding subscription.
pub struct RepositoryRequest {
    pub repository: Repository,
    pub triggers: BTreeSet<Trigger>,
}

impl RepositoryRequest {
    fn address(&self) -> (&str, &str) {
        self.repository.full_name().split_once('/').unwrap()
    }

    fn requests(&self, signal: Signal) -> bool {
        self.triggers
            .iter()
            .any(|trigger| Signal::from(*trigger) == signal)
    }

    fn requests_actions(&self) -> bool {
        self.requests(Signal::WorkflowRuns) || self.requests(Signal::WorkflowJobs)
    }

    fn reads_details(&self) -> bool {
        self.requests(Signal::UnresolvedComments) || self.requests_actions()
    }

    fn initial_coverage(&self) -> BTreeMap<Signal, Coverage> {
        let mut coverage = BTreeMap::from([(Signal::PullRequests, Coverage::Complete)]);
        for &trigger in &self.triggers {
            let signal = Signal::from(trigger);
            let value = match signal {
                Signal::WorkflowRuns | Signal::WorkflowJobs => Coverage::Partial,
                _ => Coverage::Complete,
            };
            coverage.insert(signal, value);
        }
        coverage
    }
}

/// Typed result for the baseline, with diagnostics for requested signals and the PR roster.
/// Unrequested signals have no coverage entry. Only selected complete triggers reach the baseline.
pub struct RepositoryResult {
    pub snapshot: Snapshot,
    pub coverage: BTreeMap<Signal, Coverage>,
}

/// The configured GraphQL endpoint and bounds for one notification poll.
pub struct Endpoints {
    pub graphql_origin: Origin,
    pub graphql_target: String,
    pub maximum_response_bytes: usize,
    /// Maximum pages for each PR, thread or reply connection, including its initial page.
    pub maximum_pages_per_connection: usize,
}

/// Mechanical field decoding using the same URL and ISO-8601 acceptance as other GitHub reads.
pub trait ResponseFields {
    fn url(&self, raw: &str) -> Option<String>;
    fn is_date(&self, raw: &str) -> bool;
}

/// One compound poll, with at most four repositories active under one pinned authenticated scope.
/// The caller controls scheduling and checks its operation ticket before applying the snapshots.
pub struct Poll {
    endpoints: Endpoints,
    scope: Option<ReadScope>,
    queued: VecDeque<(usize, RepositoryRequest)>,
    active: Vec<ActiveRead>,
    results: Option<Vec<Option<RepositoryResult>>>,
}

impl Poll {
    /// Begins the selected repository reads. An empty selection makes no request and needs no scope.
    /// Otherwise, use the current authenticated scope issued for the scheduled poll.
    pub fn start(
        endpoints: Endpoints,
        scope: Option<ReadScope>,
        requests: impl IntoIterator<Item = RepositoryRequest>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Self, ReadError> {
        let queued: VecDeque<_> = requests
            .into_iter()
            .filter(|request| !request.triggers.is_empty())
            .enumerate()
            .collect();
        let scope = if queued.is_empty() {
            None
        } else {
            Some(
                scope
                    .filter(|&scope| {
                        scope.partition() == Partition::Authenticated && reads.is_current(scope)
                    })
                    .ok_or(ReadError::Cancelled)?,
            )
        };
        let results = std::iter::repeat_with(|| None).take(queued.len()).collect();
        let mut poll = Self {
            endpoints,
            scope,
            queued,
            active: Vec::new(),
            results: Some(results),
        };
        poll.fill(reads)?;
        Ok(poll)
    }

    /// Applies a matching coordinator completion. Unrelated or duplicate completions are ignored.
    /// A canceled or retired poll cannot send continuations or return results.
    pub fn complete(
        &mut self,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        completion: &Completion,
        fields: &impl ResponseFields,
    ) -> Result<(), ReadError> {
        if self.scope != Some(completion.scope) {
            return Ok(());
        }
        let Some(index) = self
            .active
            .iter()
            .position(|active| active.subscription == completion.subscription)
        else {
            return Ok(());
        };
        if !reads.is_current(completion.scope)
            || completion.result.as_ref().err() == Some(&ReadError::Cancelled)
        {
            self.cancel(reads);
            return Err(ReadError::Cancelled);
        }
        let ActiveRead {
            mut repository,
            step,
            ..
        } = self.active.swap_remove(index);
        let decoder = Decoder {
            fields,
            maximum_bytes: self.endpoints.maximum_response_bytes,
        };
        let max_pages = self.endpoints.maximum_pages_per_connection.max(1);
        let next = repository.advance(step, &completion.result, &decoder, max_pages);
        if let Some(step) = next {
            self.send(reads, repository, step)?;
        } else {
            self.finish(repository);
        }
        self.fill(reads)
    }

    /// Takes the finished results once, in the input repository order. Rechecks the pinned scope
    /// even when the last response was consumed before the caller took the results.
    pub fn take_results(
        &mut self,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Option<Vec<RepositoryResult>>, ReadError> {
        if self.scope.is_some_and(|scope| !reads.is_current(scope)) {
            self.cancel(reads);
            return Err(ReadError::Cancelled);
        }
        if !self.active.is_empty() || !self.queued.is_empty() {
            return Ok(None);
        }
        Ok(self
            .results
            .take()
            .map(|results| results.into_iter().map(Option::unwrap).collect()))
    }

    /// Cancels this poll's subscribers. Other coordinator subscribers keep their reads.
    pub fn cancel(&mut self, reads: &mut ReadCoordinator<impl Clock, impl Transport>) {
        for active in self.active.drain(..) {
            reads.cancel(active.subscription);
        }
        self.queued.clear();
        self.scope = None;
        self.results = None;
    }

    fn fill(
        &mut self,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ReadError> {
        while self.active.len() < MAX_ACTIVE_REPOSITORIES {
            let Some((index, request)) = self.queued.pop_front() else {
                break;
            };
            self.send(
                reads,
                RepositoryRead::new(index, request),
                Step::Listing {
                    compact: false,
                    cursor: None,
                },
            )?;
        }
        Ok(())
    }

    fn send(
        &mut self,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        mut repository: RepositoryRead,
        step: Step,
    ) -> Result<(), ReadError> {
        let request = self.endpoints.request(&repository.request, &step);
        match reads.subscribe(self.scope.ok_or(ReadError::Cancelled)?, request) {
            Ok(subscription) => self.active.push(ActiveRead {
                subscription,
                repository,
                step,
            }),
            Err(ReadError::Cancelled) => {
                self.cancel(reads);
                return Err(ReadError::Cancelled);
            }
            Err(_) => {
                repository.mark_incomplete(&step);
                self.finish(repository);
            }
        }
        Ok(())
    }

    fn finish(&mut self, repository: RepositoryRead) {
        let index = repository.index;
        self.results.as_mut().unwrap()[index] = Some(repository.result());
    }
}

struct ActiveRead {
    subscription: Subscription,
    repository: RepositoryRead,
    step: Step,
}
