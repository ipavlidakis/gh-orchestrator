//! Scheduler fixture composition. The bridge owns lease admission, its existing coordinator,
//! transport, HTTP completions, and the wire. This module owns only scheduled feature state.

use gh_rust_github_core::dashboard::recovery::{
    Checkpoint, Configuration as DashboardConfiguration, DashboardRecovery,
};
use gh_rust_github_core::dashboard::{CatalogError, DashboardCatalog, DashboardGeneration};
use gh_rust_github_core::notifications::reader::{Endpoints, RepositoryRequest, ResponseFields};
use gh_rust_github_core::notifications::replay::{
    Cursor, Delivery, Feed, Peer, ScheduledPoll, ScopeGeneration,
};
use gh_rust_github_core::notifications::{Scope, Subscription, Subscriptions, Trigger};
use gh_rust_github_core::reads::{
    Clock, Completion, CredentialScope, Partition, ReadCoordinator, SessionIdentity, Transport,
};
use gh_rust_github_core::scheduling::{
    Configuration as Cadence, Effect, Operation, Scheduler, Timeline,
};
use gh_rust_github_core::settings_catalog::Repository;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Eq, PartialEq)]
pub(super) struct NotificationRepository {
    pub(super) repository: Repository,
    pub(super) triggers: BTreeSet<Trigger>,
    pub(super) workflow_names: BTreeSet<String>,
    pub(super) job_names_by_workflow: BTreeMap<String, BTreeSet<String>>,
}

impl NotificationRepository {
    fn request(&self) -> RepositoryRequest {
        RepositoryRequest::new(self.repository.clone(), self.triggers.clone())
            .with_workflow_filters(
                self.workflow_names.clone(),
                self.job_names_by_workflow.clone(),
            )
    }

    fn subscription(&self) -> Subscription {
        Subscription {
            repository: self.repository.full_name().into(),
            triggers: self.triggers.clone(),
            workflow_names: self.workflow_names.clone(),
            job_names_by_workflow: self.job_names_by_workflow.clone(),
        }
    }
}

#[derive(Eq, PartialEq)]
pub(super) struct NotificationConfiguration {
    pub(super) scope: ScopeGeneration,
    pub(super) repositories: Vec<NotificationRepository>,
}

pub(super) struct Configuration {
    pub(super) dashboard: DashboardConfiguration,
    pub(super) notifications: NotificationConfiguration,
    pub(super) retired_notifications: BTreeSet<Scope>,
    pub(super) interval_seconds: i64,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) enum ConfigureError {
    StalePeer,
    StaleNotifications,
    Dashboard(CatalogError),
}

struct NotificationWork {
    operation: Operation,
    poll: ScheduledPoll,
}

/// One fixture incarnation. Pass a clone of the exact clock used by the existing coordinator.
/// The bridge advances that clock before invoking either wake path and pumps its own retries.
pub(super) struct Driver<C> {
    incarnation: u128,
    clock: C,
    endpoints: Endpoints,
    account: Option<SessionIdentity>,
    peer: Option<CredentialScope>,
    scheduler: Scheduler,
    dashboard: DashboardRecovery,
    feed: Feed,
    notifications: Option<NotificationConfiguration>,
    last_notification_epoch: Option<u64>,
    poll: Option<NotificationWork>,
}

impl<C: Clock> Driver<C> {
    pub(super) fn catalog(&self) -> &DashboardCatalog {
        self.dashboard.catalog()
    }

    pub(super) fn next_wake(&self) -> Option<std::time::Duration> {
        self.peer?;
        [Timeline::Dashboard, Timeline::Notifications]
            .into_iter()
            .filter_map(|timeline| self.scheduler.deadline(timeline))
            .min()
    }

    pub(super) fn new(incarnation: u128, clock: C, endpoints: Endpoints) -> Self {
        let dashboard = DashboardRecovery::new(
            incarnation,
            endpoints.graphql_origin.clone(),
            endpoints.graphql_target.clone(),
            endpoints.maximum_response_bytes,
        );
        Self {
            incarnation,
            clock,
            endpoints,
            account: None,
            peer: None,
            scheduler: Scheduler::default(),
            dashboard,
            feed: Feed::new(incarnation, 64),
            notifications: None,
            last_notification_epoch: None,
            poll: None,
        }
    }

    /// Call after the bridge admits the credential in the coordinator, and after any outgoing
    /// peer was detached. An equivalent installation keeps both logical scopes and deadlines.
    pub(super) fn install(
        &mut self,
        peer: CredentialScope,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) -> bool {
        if self.peer.is_some_and(|active| active != peer) || !has_lease(reads, peer) {
            return false;
        }
        if let Some(previous) = self.account.filter(|&account| account != peer.session) {
            self.retire(previous, reads);
        }
        self.account = Some(peer.session);
        self.peer = Some(peer);
        self.feed.install(peer);
        let effects = self.scheduler.install(peer);
        self.drive(effects, reads);
        true
    }

    /// Call before removing the outgoing coordinator lease. Route the coordinator's canceled
    /// completions through `complete` so the dashboard ticket drains without publication.
    pub(super) fn detach(
        &mut self,
        peer: CredentialScope,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        if self.peer != Some(peer) {
            return;
        }
        self.dashboard.detach(peer, &self.scheduler);
        self.feed.detach(peer);
        self.peer = None;
        for effect in self.scheduler.detach(peer) {
            if let Effect::Cancel(operation) = effect
                && operation.timeline() == Timeline::Notifications
            {
                self.cancel_poll(operation, reads);
            }
        }
    }

    /// Call before routing a retired credential's completions, including an authenticated
    /// rejection. Keep the notification epoch watermark across account replacement.
    pub(super) fn retire(
        &mut self,
        account: SessionIdentity,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        if self.account != Some(account) {
            return;
        }
        self.account = None;
        self.peer = None;
        self.dashboard
            .retire_account(account, &mut self.scheduler, reads);
        self.feed.retire(account);
        self.notifications = None;
        let effects = self.scheduler.retire(account);
        self.drive(effects, reads);
    }

    pub(super) fn configure(
        &mut self,
        peer: CredentialScope,
        configuration: Configuration,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) -> Result<(), ConfigureError> {
        if self.peer != Some(peer) || !has_lease(reads, peer) {
            return Err(ConfigureError::StalePeer);
        }
        let Configuration {
            dashboard,
            notifications,
            retired_notifications,
            interval_seconds,
        } = configuration;
        let notification_changed = self.notifications.as_ref() != Some(&notifications);
        let notification_generation = notifications.scope.generation;
        if notification_generation.account != peer.session
            || notification_changed
                && self
                    .last_notification_epoch
                    .is_some_and(|epoch| epoch >= notification_generation.epoch)
        {
            return Err(ConfigureError::StaleNotifications);
        }
        let cadence = Cadence {
            dashboard_scope: dashboard.generation.configuration,
            notification_scope: notifications
                .repositories
                .iter()
                .any(|repo| !repo.triggers.is_empty())
                .then_some(notifications.scope.configuration),
            interval_seconds,
        };
        self.dashboard
            .configure(peer, dashboard, &mut self.scheduler, reads)
            .map_err(ConfigureError::Dashboard)?;
        if notification_changed {
            let subscriptions = Subscriptions::new(
                notifications
                    .repositories
                    .iter()
                    .map(NotificationRepository::subscription),
            );
            if !self.feed.configure(
                peer,
                notifications.scope,
                subscriptions,
                &retired_notifications,
            ) {
                return Err(ConfigureError::StaleNotifications);
            }
            self.last_notification_epoch = Some(notification_generation.epoch);
            self.notifications = Some(notifications);
        }
        let effects = self.scheduler.configure(peer, cadence, self.clock.now());
        self.drive(effects, reads);
        Ok(())
    }

    /// The bridge has already advanced the shared clock, including across sleep.
    pub(super) fn wake(&mut self, reads: &mut ReadCoordinator<C, impl Transport>) {
        let now = self.clock.now();
        for timeline in [Timeline::Dashboard, Timeline::Notifications] {
            if let Some(effect) = self.scheduler.wake(timeline, now) {
                self.drive([effect], reads);
            }
        }
    }

    pub(super) fn refresh_dashboard(
        &mut self,
        peer: CredentialScope,
        generation: DashboardGeneration,
        after_mutation: bool,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) -> Option<Operation> {
        self.dashboard
            .refresh(peer, generation, after_mutation, &mut self.scheduler, reads)
    }

    pub(super) fn pending(&self, operation: Operation) -> bool {
        self.scheduler.is_pending(operation)
    }

    pub(super) fn cancel_dashboard(
        &mut self,
        operation: Operation,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        self.dashboard.cancel(operation, &mut self.scheduler, reads);
    }

    /// Route every coordinator outcome once. Each core feature accepts only its own subscriber.
    /// The existing bridge callbacks supply URL/date validation and canonical name conversion.
    pub(super) fn complete(
        &mut self,
        completion: &Completion,
        fields: &impl ResponseFields,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        self.dashboard
            .complete(completion, &mut self.scheduler, reads);
        let Some(work) = &mut self.poll else { return };
        if work
            .poll
            .complete(&self.feed, &mut self.scheduler, reads, completion, fields)
            .is_err()
            || work
                .poll
                .finish(&mut self.feed, &mut self.scheduler, reads)
                .is_err()
            || !self.scheduler.is_active(work.operation)
        {
            self.poll = None;
        }
    }

    /// The signed adapter observes this checkpoint on its serialized bridge executor.
    pub(super) fn dashboard_checkpoint(&self) -> Checkpoint<'_> {
        self.dashboard.checkpoint()
    }

    /// The adapter owns peer-verified subscriptions and waiters, and maps this delivery to v2.
    pub(super) fn notification_cursor(&self) -> Option<Cursor> {
        let peer = self.peer?;
        match self.notification_delivery(peer, None)? {
            Delivery::Snapshot(cursor) => Some(cursor),
            Delivery::Events(_) => None,
        }
    }

    pub(super) fn notification_delivery(
        &self,
        credential: CredentialScope,
        after: Option<Cursor>,
    ) -> Option<Delivery> {
        self.feed.delivery(
            Peer {
                incarnation: self.incarnation,
                credential,
            },
            after,
        )
    }

    fn drive(
        &mut self,
        effects: impl IntoIterator<Item = Effect>,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        for effect in effects {
            match effect {
                Effect::Start(operation) if operation.timeline() == Timeline::Dashboard => {
                    self.dashboard.start(operation, &mut self.scheduler, reads)
                }
                Effect::Start(operation) => self.start_poll(operation, reads),
                Effect::Cancel(operation) if operation.timeline() == Timeline::Dashboard => {
                    self.dashboard.cancel(operation, &mut self.scheduler, reads)
                }
                Effect::Cancel(operation) => self.cancel_poll(operation, reads),
            }
        }
    }

    fn start_poll(&mut self, operation: Operation, reads: &mut ReadCoordinator<C, impl Transport>) {
        let Some(settings) = &self.notifications else {
            self.scheduler.finish(operation);
            return;
        };
        let endpoints = &self.endpoints;
        let endpoints = Endpoints {
            graphql_origin: endpoints.graphql_origin.clone(),
            graphql_target: endpoints.graphql_target.clone(),
            rest_origin: endpoints.rest_origin.clone(),
            rest_base_path: endpoints.rest_base_path.clone(),
            maximum_response_bytes: endpoints.maximum_response_bytes,
            maximum_pages_per_connection: endpoints.maximum_pages_per_connection,
            maximum_runs_per_repository: endpoints.maximum_runs_per_repository,
        };
        let poll = self.feed.start_poll(
            operation,
            &self.scheduler,
            settings.scope,
            endpoints,
            settings
                .repositories
                .iter()
                .map(NotificationRepository::request),
            reads,
        );
        match poll {
            Ok(mut poll) => {
                if poll
                    .finish(&mut self.feed, &mut self.scheduler, reads)
                    .is_ok()
                    && self.scheduler.is_active(operation)
                {
                    self.poll = Some(NotificationWork { operation, poll });
                }
            }
            Err(_) => {
                self.scheduler.finish(operation);
            }
        }
    }

    fn cancel_poll(
        &mut self,
        operation: Operation,
        reads: &mut ReadCoordinator<C, impl Transport>,
    ) {
        if let Some(mut work) = self.poll.take_if(|work| work.operation == operation) {
            work.poll.cancel(&mut self.scheduler, reads);
        } else {
            self.scheduler.finish(operation);
        }
    }
}

fn has_lease(reads: &ReadCoordinator<impl Clock, impl Transport>, peer: CredentialScope) -> bool {
    reads
        .scope(Partition::Authenticated)
        .and_then(|scope| scope.lease())
        == Some(peer.lease)
}
