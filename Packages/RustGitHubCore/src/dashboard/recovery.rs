//! Retained dashboard snapshots and reconnect recovery through the existing scheduler.

use super::{
    CatalogError, DashboardCatalog, DashboardCategory, DashboardGeneration, DashboardRefresh,
    DashboardSnapshot, GraphQlListingError, ListingCategory,
};
use crate::reads::{
    Clock, Completion, CredentialScope, Origin, Partition, RateLimit, ReadCoordinator, ReadError,
    ReadScope, SessionIdentity, Subscription, Transport,
};
use crate::scheduling::{Effect, Operation, Scheduler, Timeline};
use std::time::Duration;

/// Effective listing inputs. Changes to the listing need a new logical generation.
#[derive(Eq, PartialEq)]
pub struct Configuration {
    pub generation: DashboardGeneration,
    pub category: DashboardCategory,
    pub observed_repositories: Vec<String>,
    pub page_size: i64,
}

/// A terminal listing failure with the source error preserved.
#[derive(Debug, Eq, PartialEq)]
pub enum Failure {
    Catalog(CatalogError),
    GraphQl(GraphQlListingError),
    Read(ReadError),
}

/// Presentation state. Loading and failures keep the last committed listing.
#[derive(Debug, Eq, PartialEq)]
pub enum Status {
    Loading,
    Ready,
    Stale(Failure),
    Throttled(RateLimit),
}

/// The collapsed dashboard state, with a revision local to its logical generation.
#[derive(Debug, Eq, PartialEq)]
pub struct Checkpoint<'a> {
    pub incarnation: u128,
    pub generation: Option<DashboardGeneration>,
    pub revision: u64,
    pub status: &'a Status,
    pub last_good: Option<&'a DashboardSnapshot>,
    /// Completion time on the same monotonic clock as the read coordinator.
    pub refreshed_at: Option<Duration>,
}

struct Work {
    operation: Operation,
    refresh: DashboardRefresh,
    scope: ReadScope,
    subscription: Subscription,
}

struct Interrupted {
    owner: Operation,
    revision: u64,
}

/// Dashboard state for one helper incarnation. Create new state on helper replacement.
/// The caller owns peer installation, timers and coordinator transport.
pub struct DashboardRecovery {
    incarnation: u128,
    origin: Origin,
    target: String,
    maximum_response_bytes: usize,
    catalog: DashboardCatalog,
    configuration: Option<Configuration>,
    peer: Option<CredentialScope>,
    status: Status,
    revision: u64,
    refreshed_at: Option<Duration>,
    work: Option<Work>,
    interrupted: Option<Interrupted>,
    refresh_after_current: Option<Operation>,
}

impl DashboardRecovery {
    pub fn new(
        incarnation: u128,
        origin: Origin,
        target: impl Into<String>,
        maximum_response_bytes: usize,
    ) -> Self {
        Self {
            incarnation,
            origin,
            target: target.into(),
            maximum_response_bytes,
            catalog: DashboardCatalog::new(incarnation),
            configuration: None,
            peer: None,
            status: Status::Loading,
            revision: 0,
            refreshed_at: None,
            work: None,
            interrupted: None,
            refresh_after_current: None,
        }
    }

    pub fn checkpoint(&self) -> Checkpoint<'_> {
        Checkpoint {
            incarnation: self.incarnation,
            generation: self
                .configuration
                .as_ref()
                .map(|settings| settings.generation),
            revision: self.revision,
            status: &self.status,
            refreshed_at: self.refreshed_at,
            last_good: self
                .configuration
                .as_ref()
                .and_then(|settings| self.catalog.last_good(settings.category)),
        }
    }

    /// Exposes the retained catalog for existing downstream reference admission.
    pub fn catalog(&self) -> &DashboardCatalog {
        &self.catalog
    }

    /// Acknowledges the listing settings for the admitted peer. Use the same configuration ID
    /// as the scheduler's dashboard scope. Apply this before driving any new start effect.
    /// An equivalent configuration can authorize recovery after the old work has drained.
    pub fn configure(
        &mut self,
        peer: CredentialScope,
        settings: Configuration,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), CatalogError> {
        if settings.generation.account != peer.session || current_scope(reads, peer).is_none() {
            return Err(CatalogError::StaleGeneration);
        }
        if let Some(previous) = &self.configuration {
            if previous.generation == settings.generation && *previous != settings {
                return Err(CatalogError::StaleGeneration);
            }
        }
        self.catalog.install(settings.generation)?;
        if self.configuration.as_ref() != Some(&settings) {
            self.reset(scheduler, reads);
            self.configuration = Some(settings);
        }
        self.peer = Some(peer);
        self.resume(scheduler, reads);
        Ok(())
    }

    /// Records a physical loss before detaching the same peer from the scheduler/coordinator.
    /// Feed the coordinator's terminal completion back after the outgoing read drains.
    pub fn detach(&mut self, peer: CredentialScope, scheduler: &Scheduler) {
        if self.peer != Some(peer) {
            return;
        }
        self.peer = None;
        if let Some(work) = &self.work {
            if work.operation.credential() == peer
                && scheduler.is_active(work.operation)
                && self.status == Status::Loading
            {
                self.interrupted = Some(Interrupted {
                    owner: work.operation,
                    revision: self.revision,
                });
            }
        }
    }

    /// Drops retained or interrupted state for a retired account, including while detached.
    pub fn retire_account(
        &mut self,
        account: SessionIdentity,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self
            .configuration
            .as_ref()
            .is_some_and(|settings| settings.generation.account == account)
        {
            self.catalog.retire_account(account);
            self.reset(scheduler, reads);
            self.configuration = None;
            self.peer = None;
        }
    }

    /// Requests a refresh for the current peer and listing generation. Overlapping ordinary
    /// requests coalesce. A confirmed mutation during a read requests one fresh listing when
    /// that ticket drains. The caller reports the mutation after confirmation.
    pub fn refresh(
        &mut self,
        peer: CredentialScope,
        generation: DashboardGeneration,
        after_mutation: bool,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Option<Operation> {
        if self.peer != Some(peer)
            || !self
                .configuration
                .as_ref()
                .is_some_and(|settings| settings.generation == generation)
        {
            return None;
        }
        let Some(scope) = current_scope(reads, peer) else {
            return None;
        };
        if let Some(work) = &self.work {
            if after_mutation && work.scope == scope && scheduler.is_pending(work.operation) {
                self.refresh_after_current = Some(work.operation);
            }
            return None;
        }
        self.start_if_idle(peer, generation.configuration, scheduler, reads)
    }

    /// Drives a dashboard start effect from the existing scheduler.
    pub fn start(
        &mut self,
        operation: Operation,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if operation.timeline() != Timeline::Dashboard
            || !scheduler.is_active(operation)
            || self
                .work
                .as_ref()
                .is_some_and(|work| work.operation == operation)
        {
            return;
        }
        let Some(scope) = self.admission(operation, reads) else {
            scheduler.finish(operation);
            return;
        };
        let settings = self.configuration.as_ref().unwrap();
        let repositories: Vec<_> = settings
            .observed_repositories
            .iter()
            .map(String::as_str)
            .collect();
        let category = match settings.category {
            DashboardCategory::Authored => ListingCategory::Authored,
            DashboardCategory::ReviewRequested => ListingCategory::ReviewRequested,
            DashboardCategory::Observed => ListingCategory::Observed(&repositories),
        };
        let refresh = self.catalog.begin(
            settings.generation,
            category,
            self.origin.clone(),
            &self.target,
            settings.page_size,
        );
        self.interrupted = None;
        self.set_status(Status::Loading);
        match refresh {
            Ok(refresh) => self.next(operation, refresh, scope, scheduler, reads),
            Err(error) => self.fail(operation, scope, Failure::Catalog(error), scheduler, reads),
        }
    }

    /// Applies a matching response and admits another page only under the current ticket and
    /// read scope. An old terminal may release the interrupted slot without publishing.
    pub fn complete(
        &mut self,
        completion: &Completion,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        let Some(Work {
            operation,
            mut refresh,
            scope,
            ..
        }) = self.work.take_if(|work| {
            completion.subscription == work.subscription && completion.scope == work.scope
        })
        else {
            return;
        };
        if !scheduler.is_active(operation)
            || self.peer != Some(operation.credential())
            || !reads.is_current(scope)
            || completion.result.as_ref().err() == Some(&ReadError::Cancelled)
        {
            self.finish(operation, scope, scheduler, reads);
            return;
        }
        match &completion.result {
            Ok(bytes) => {
                match self.catalog.accept_graphql_page(
                    &mut refresh,
                    bytes,
                    self.maximum_response_bytes,
                ) {
                    Ok(()) => self.next(operation, refresh, scope, scheduler, reads),
                    Err(error) => {
                        self.fail(operation, scope, Failure::GraphQl(error), scheduler, reads)
                    }
                }
            }
            Err(error) => self.fail(
                operation,
                scope,
                Failure::Read(error.clone()),
                scheduler,
                reads,
            ),
        }
    }

    /// Explicit cancellation disqualifies an interrupted retry for this exact ticket.
    pub fn cancel(
        &mut self,
        operation: Operation,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self
            .interrupted
            .as_ref()
            .is_some_and(|interrupted| interrupted.owner == operation)
        {
            self.interrupted = None;
        }
        if let Some(work) = self
            .work
            .as_ref()
            .filter(|work| work.operation == operation)
        {
            scheduler.cancel(operation);
            if let Some(completion) = reads.cancel(work.subscription) {
                self.complete(&completion, scheduler, reads);
            }
        } else if operation.timeline() == Timeline::Dashboard
            && scheduler.cancel(operation).is_some()
        {
            // A start effect may have been canceled before the driver submitted it.
            scheduler.finish(operation);
        }
    }

    fn admission(
        &self,
        operation: Operation,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Option<ReadScope> {
        let settings = self.configuration.as_ref()?;
        let peer = self.peer?;
        if self.work.is_some()
            || peer != operation.credential()
            || settings.generation.configuration != operation.scope()
        {
            return None;
        }
        // Reserve room for loading and its terminal, or only the terminal when already loading.
        self.revision
            .checked_add(if self.status == Status::Loading { 1 } else { 2 })?;
        current_scope(reads, peer)
    }

    fn resume(
        &mut self,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        let (Some(peer), Some(settings), Some(interrupted)) =
            (self.peer, &self.configuration, &self.interrupted)
        else {
            return;
        };
        if self.work.is_none() && interrupted.revision == self.revision {
            self.start_if_idle(peer, settings.generation.configuration, scheduler, reads);
        }
    }

    fn start_if_idle(
        &mut self,
        peer: CredentialScope,
        configuration: u128,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Option<Operation> {
        if let Some(Effect::Start(operation)) = scheduler.refresh_dashboard(peer, configuration) {
            self.start(operation, scheduler, reads);
            return Some(operation);
        }
        None
    }

    fn finish(
        &mut self,
        operation: Operation,
        scope: ReadScope,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> bool {
        let publish = scheduler.finish(operation);
        let queued = self
            .refresh_after_current
            .take_if(|owner| *owner == operation)
            .is_some();
        if self
            .interrupted
            .as_ref()
            .is_some_and(|interrupted| interrupted.owner == operation)
        {
            // Restarting the interrupted checkpoint also satisfies the pending refresh.
            self.resume(scheduler, reads);
            return false;
        }
        if queued {
            let peer = operation.credential();
            if self.peer == Some(peer) && reads.is_current(scope) {
                self.start_if_idle(peer, operation.scope(), scheduler, reads);
            }
            return false;
        }
        publish
    }

    fn next(
        &mut self,
        operation: Operation,
        refresh: DashboardRefresh,
        scope: ReadScope,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if let Some(request) = refresh.request() {
            match reads.subscribe(scope, request) {
                Ok(subscription) => {
                    self.work = Some(Work {
                        operation,
                        refresh,
                        scope,
                        subscription,
                    })
                }
                Err(error) => self.fail(operation, scope, Failure::Read(error), scheduler, reads),
            }
        } else if self.finish(operation, scope, scheduler, reads) {
            match self.catalog.publish(refresh) {
                Ok(_) => {
                    self.refreshed_at = Some(reads.now());
                    self.set_status(Status::Ready);
                }
                Err(error) => self.set_status(Status::Stale(Failure::Catalog(error))),
            }
        }
    }

    fn fail(
        &mut self,
        operation: Operation,
        scope: ReadScope,
        failure: Failure,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if self.finish(operation, scope, scheduler, reads) {
            match failure {
                Failure::Read(ReadError::Cancelled) => {}
                Failure::Read(ReadError::RateLimited(limit)) => {
                    self.set_status(Status::Throttled(limit))
                }
                failure => self.set_status(Status::Stale(failure)),
            }
        }
    }

    fn set_status(&mut self, status: Status) {
        if status != self.status {
            self.revision += 1;
            self.status = status;
        }
    }

    fn reset(
        &mut self,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        if let Some(work) = self.work.take() {
            reads.cancel(work.subscription);
            scheduler.finish(work.operation);
        }
        self.interrupted = None;
        self.refresh_after_current = None;
        self.status = Status::Loading;
        self.revision = 0;
        self.refreshed_at = None;
    }
}

fn current_scope(
    reads: &ReadCoordinator<impl Clock, impl Transport>,
    peer: CredentialScope,
) -> Option<ReadScope> {
    reads.scope(Partition::Authenticated).filter(|scope| {
        scope.lease() == Some(peer.lease)
            && reads.retained_authenticated_identity() == Some(peer.session)
    })
}
