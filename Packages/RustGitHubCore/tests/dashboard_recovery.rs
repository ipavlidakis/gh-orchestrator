use gh_rust_github_core::dashboard::recovery::{Configuration, DashboardRecovery, Failure, Status};
use gh_rust_github_core::dashboard::{CatalogError, DashboardCategory, DashboardGeneration};
use gh_rust_github_core::reads::{
    AttemptId, CacheHeaders, Clock, Completion, CredentialScope, LeaseId, LimitKind, Origin,
    Partition, RateLimit, ReadCoordinator, ReadError, ReadKind, ReadPolicy, ReadRequest, ReadScope,
    Response, SessionIdentity, Transport, Validator,
};
use gh_rust_github_core::scheduling::{
    Configuration as Cadence, Effect, Operation, Scheduler, Timeline,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const HELPER: u128 = 100;
const FIRST: CredentialScope = CredentialScope {
    session: SessionIdentity(1),
    lease: LeaseId(1),
};
const SECOND: CredentialScope = CredentialScope {
    lease: LeaseId(2),
    ..FIRST
};
const THIRD: CredentialScope = CredentialScope {
    lease: LeaseId(3),
    ..FIRST
};
const OTHER: CredentialScope = CredentialScope {
    session: SessionIdentity(2),
    lease: LeaseId(4),
};
const INITIAL: DashboardGeneration = DashboardGeneration {
    account: FIRST.session,
    configuration: 20,
    epoch: 1,
};
const CHANGED: DashboardGeneration = DashboardGeneration {
    configuration: 21,
    epoch: 2,
    ..INITIAL
};
const REPLACED: DashboardGeneration = DashboardGeneration {
    account: OTHER.session,
    ..CHANGED
};

struct TestClock(Rc<Cell<Duration>>);

impl Clock for TestClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

#[derive(Default)]
struct Wire {
    sent: Vec<(AttemptId, ReadScope, ReadRequest)>,
    canceled: Vec<AttemptId>,
}

struct FakeTransport(Rc<RefCell<Wire>>);

impl Transport for FakeTransport {
    fn send(
        &mut self,
        attempt: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        assert!(validator.is_none());
        self.0
            .borrow_mut()
            .sent
            .push((attempt, scope, request.clone()));
    }

    fn cancel(&mut self, attempt: AttemptId) {
        self.0.borrow_mut().canceled.push(attempt);
    }
}

fn seconds(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn dashboard(incarnation: u128) -> DashboardRecovery {
    DashboardRecovery::new(
        incarnation,
        Origin::new("https", "fixture.invalid", None),
        "/graphql",
        4096,
    )
}

fn listing(title: &str, next: Option<&str>) -> String {
    let cursor = next.map_or("null".into(), |cursor| format!("\"{cursor}\""));
    format!(
        r#"{{"data":{{"search":{{"issueCount":2,"pageInfo":{{"hasNextPage":{},"endCursor":{cursor}}},"nodes":[{{"__typename":"PullRequest","repository":{{"nameWithOwner":"fixture/project"}},"number":1,"title":"{title}","isDraft":false,"headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","url":"https://fixture.invalid/pull/1","updatedAt":"2026-10-10T00:00:00Z"}}]}}}}}}"#,
        next.is_some(),
    )
}

struct Fixture {
    clock: Rc<Cell<Duration>>,
    wire: Rc<RefCell<Wire>>,
    scheduler: Scheduler,
    dashboard: DashboardRecovery,
    reads: ReadCoordinator<TestClock, FakeTransport>,
    peer: CredentialScope,
}

impl Fixture {
    fn new() -> Self {
        let clock = Rc::new(Cell::new(Duration::ZERO));
        let wire = Rc::new(RefCell::new(Wire::default()));
        let mut fixture = Self {
            scheduler: Scheduler::default(),
            dashboard: dashboard(HELPER),
            reads: ReadCoordinator::new(
                TestClock(clock.clone()),
                FakeTransport(wire.clone()),
                ReadPolicy::STANDARD,
            ),
            clock,
            wire,
            peer: FIRST,
        };
        fixture.install(FIRST);
        fixture
    }

    fn install(&mut self, peer: CredentialScope) {
        assert!(self.reads.install_credentials(peer).unwrap().is_empty());
        assert!(self.scheduler.install(peer).is_empty());
        self.peer = peer;
    }

    fn configure(
        &mut self,
        generation: DashboardGeneration,
        category: DashboardCategory,
        interval: i64,
        notification_scope: Option<u128>,
    ) {
        self.dashboard
            .configure(
                self.peer,
                Configuration {
                    generation,
                    category,
                    observed_repositories: vec!["fixture/project".into()],
                    page_size: 20,
                },
                &mut self.scheduler,
                &mut self.reads,
            )
            .unwrap();
        let effects = self.scheduler.configure(
            self.peer,
            Cadence {
                dashboard_scope: generation.configuration,
                notification_scope,
                interval_seconds: interval,
            },
            self.clock.get(),
        );
        for effect in effects {
            if let Effect::Start(operation) = effect {
                if operation.timeline() == Timeline::Dashboard {
                    self.start(operation);
                } else {
                    assert!(self.scheduler.finish(operation));
                }
            }
        }
    }

    fn unchanged_settings(&mut self) {
        self.configure(INITIAL, DashboardCategory::Observed, 60, None);
    }

    fn seed(&mut self) {
        self.unchanged_settings();
        self.reply(0, 200, &listing("Last good", None), None);
        assert_eq!(self.dashboard.checkpoint().status, &Status::Ready);
        assert_eq!(self.title(), "Last good");
    }

    fn start(&mut self, operation: Operation) {
        self.dashboard
            .start(operation, &mut self.scheduler, &mut self.reads);
    }

    fn manual(&mut self) -> Operation {
        let generation = self.dashboard.checkpoint().generation.unwrap();
        let Effect::Start(operation) = self
            .scheduler
            .refresh_dashboard(self.peer, generation.configuration)
            .unwrap()
        else {
            panic!("expected dashboard start")
        };
        self.start(operation);
        operation
    }

    fn refresh(
        &mut self,
        peer: CredentialScope,
        generation: DashboardGeneration,
        after_mutation: bool,
    ) {
        self.dashboard.refresh(
            peer,
            generation,
            after_mutation,
            &mut self.scheduler,
            &mut self.reads,
        );
    }

    fn wake(&mut self, time: u64) {
        self.clock.set(seconds(time));
        if let Some(Effect::Start(operation)) =
            self.scheduler.wake(Timeline::Dashboard, self.clock.get())
        {
            self.start(operation);
        }
    }

    fn detach(&mut self) -> Vec<Completion> {
        self.dashboard.detach(self.peer, &self.scheduler);
        self.scheduler.detach(self.peer);
        self.reads.detach_credentials(self.peer)
    }

    fn cancel(&mut self, operation: Operation) {
        self.dashboard
            .cancel(operation, &mut self.scheduler, &mut self.reads);
    }

    fn response(
        &mut self,
        index: usize,
        status: u16,
        body: &str,
        rate_limit: Option<RateLimit>,
    ) -> Vec<Completion> {
        let attempt = self.wire.borrow().sent[index].0;
        self.reads.complete(
            attempt,
            Ok(Response {
                status,
                body: body.as_bytes().into(),
                cache: CacheHeaders::default(),
                rate_limit,
            }),
        )
    }

    fn apply(&mut self, completions: &[Completion]) {
        for completion in completions {
            self.dashboard
                .complete(completion, &mut self.scheduler, &mut self.reads);
        }
    }

    fn reply(&mut self, index: usize, status: u16, body: &str, rate_limit: Option<RateLimit>) {
        let completions = self.response(index, status, body, rate_limit);
        assert_eq!(completions.len(), 1);
        self.apply(&completions);
    }

    fn sends(&self) -> usize {
        self.wire.borrow().sent.len()
    }

    fn title(&self) -> &str {
        &self.dashboard.checkpoint().last_good.unwrap().rows[0].title
    }
}

#[test]
fn initial_and_healthy_checkpoints_retain_rows_revisions_and_references_without_http() {
    let mut fixture = Fixture::new();
    assert_eq!(fixture.dashboard.checkpoint().revision, 0);
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
    assert_eq!(fixture.dashboard.checkpoint().refreshed_at, None);
    assert!(fixture.detach().is_empty());
    fixture.install(SECOND);
    assert_eq!(fixture.dashboard.checkpoint().revision, 0);
    assert_eq!(fixture.sends(), 0);

    fixture.seed();
    let before = fixture.dashboard.checkpoint().revision;
    let snapshot = fixture.dashboard.checkpoint().last_good.unwrap().clone();
    fixture.unchanged_settings();
    assert!(fixture.detach().is_empty());
    fixture.install(THIRD);
    fixture.unchanged_settings();
    let after = fixture.dashboard.checkpoint();
    assert_eq!(after.revision, before);
    assert_eq!(after.last_good, Some(&snapshot));
    assert_eq!(after.status, &Status::Ready);
    assert_eq!(after.refreshed_at, Some(seconds(0)));
    let reference = snapshot.rows[0].reference.as_ref().unwrap();
    assert_eq!(
        fixture.dashboard.catalog().resolve(INITIAL, reference),
        Ok(reference)
    );
    assert_eq!(
        fixture.scheduler.deadline(Timeline::Dashboard),
        Some(seconds(60))
    );
    assert_eq!(fixture.sends(), 1);
}

#[test]
fn loading_stale_and_throttled_keep_the_last_good_snapshot_and_coordinator_eligibility() {
    let mut fixture = Fixture::new();
    fixture.seed();
    let original = fixture.dashboard.checkpoint().last_good.unwrap().clone();
    fixture.manual();
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
    assert_eq!(fixture.dashboard.checkpoint().last_good, Some(&original));
    assert_eq!(
        fixture.dashboard.checkpoint().refreshed_at,
        Some(seconds(0))
    );
    fixture.reply(1, 502, "", None);
    assert_eq!(
        fixture.dashboard.checkpoint().status,
        &Status::Stale(Failure::Read(ReadError::HttpStatus(502)))
    );
    assert_eq!(fixture.dashboard.checkpoint().last_good, Some(&original));
    assert_eq!(
        fixture.dashboard.checkpoint().refreshed_at,
        Some(seconds(0))
    );

    let throttle = RateLimit {
        kind: LimitKind::Primary,
        status: 403,
        resource: Some("graphql".into()),
        retry_at: seconds(121),
    };
    fixture.manual();
    fixture.reply(2, 403, "", Some(throttle.clone()));
    assert_eq!(
        fixture.dashboard.checkpoint().status,
        &Status::Throttled(throttle.clone())
    );
    assert_eq!(fixture.dashboard.checkpoint().last_good, Some(&original));
    let revision = fixture.dashboard.checkpoint().revision;
    assert!(fixture.detach().is_empty());
    fixture.install(SECOND);
    fixture.unchanged_settings();
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    fixture.wake(60);
    fixture.wake(120);
    assert_eq!(fixture.sends(), 3);
    assert_eq!(
        fixture.dashboard.checkpoint().status,
        &Status::Throttled(throttle)
    );
    assert_eq!(fixture.dashboard.checkpoint().last_good, Some(&original));
    fixture.wake(180);
    assert_eq!(fixture.sends(), 4);
    fixture.reply(3, 200, &listing("Fresh", None), None);
    assert_eq!(fixture.title(), "Fresh");
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Ready);
    assert_eq!(
        fixture.dashboard.checkpoint().refreshed_at,
        Some(seconds(180))
    );
}

#[test]
fn replacement_configure_waits_for_the_held_old_page_then_restarts_once_from_page_one() {
    let mut fixture = Fixture::new();
    fixture.seed();
    fixture.manual();
    fixture.reply(
        1,
        200,
        &listing("Uncommitted first page", Some("next")),
        None,
    );
    let held = fixture.response(
        2,
        200,
        &listing("Uncommitted next page", Some("later")),
        None,
    );
    assert_eq!(held.len(), 1);
    let revision = fixture.dashboard.checkpoint().revision;
    assert_eq!(fixture.title(), "Last good");

    assert!(fixture.detach().is_empty());
    fixture.install(SECOND);
    fixture.wake(60);
    fixture.configure(INITIAL, DashboardCategory::Observed, 120, Some(99));
    assert_eq!(fixture.sends(), 3);
    fixture.apply(&held);
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
    assert_eq!(fixture.title(), "Last good");
    {
        let wire = fixture.wire.borrow();
        let (_, outgoing, first) = &wire.sent[1];
        let (_, replacement, restarted) = &wire.sent[3];
        assert_eq!(outgoing.lease(), Some(FIRST.lease));
        assert_eq!(replacement.lease(), Some(SECOND.lease));
        assert!(first == restarted);
        assert_eq!(restarted.kind, ReadKind::GraphQl);
        assert_eq!(restarted.target, "/graphql");
        assert!(wire.sent[2].2 != *first);
    }
    fixture.apply(&held);
    fixture.unchanged_settings();
    assert!(
        fixture
            .scheduler
            .refresh_dashboard(SECOND, INITIAL.configuration)
            .is_none()
    );
    assert_eq!(fixture.sends(), 4);
    fixture.reply(3, 200, &listing("Replacement", None), None);
    assert_eq!(fixture.dashboard.checkpoint().revision, revision + 1);
    assert_eq!(fixture.title(), "Replacement");

    assert!(fixture.detach().is_empty());
    fixture.install(THIRD);
    fixture.unchanged_settings();
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.title(), "Replacement");
}

#[test]
fn an_unconfigured_peer_cannot_retry_and_a_second_loss_recovers_the_transferred_checkpoint() {
    let mut fixture = Fixture::new();
    fixture.seed();
    let first = fixture.manual();
    let revision = fixture.dashboard.checkpoint().revision;
    let disconnected = fixture.detach();
    assert_eq!(disconnected.len(), 1);
    fixture.apply(&disconnected);
    fixture.install(SECOND);
    fixture.wake(60);
    assert_eq!(fixture.sends(), 2);
    fixture.unchanged_settings();
    assert_eq!(fixture.sends(), 3);
    fixture.cancel(first);
    let disconnected_again = fixture.detach();
    assert_eq!(disconnected_again.len(), 1);
    assert_eq!(fixture.wire.borrow().canceled.len(), 2);

    fixture.install(THIRD);
    fixture.unchanged_settings();
    assert_eq!(fixture.sends(), 3);
    fixture.apply(&disconnected_again);
    fixture.apply(&disconnected);
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.wire.borrow().sent[3].1.lease(), Some(THIRD.lease));
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    assert_eq!(fixture.title(), "Last good");
    fixture.reply(3, 200, &listing("Third peer", None), None);
    assert_eq!(fixture.title(), "Third peer");
}

#[test]
fn explicit_cancellation_before_or_after_loss_prevents_recovery() {
    for while_detached in [false, true] {
        let mut fixture = Fixture::new();
        fixture.seed();
        let operation = fixture.manual();
        let held = fixture.response(1, 200, &listing("Held", Some("next")), None);
        if while_detached {
            assert!(fixture.detach().is_empty());
            fixture.cancel(operation);
        } else {
            fixture.cancel(operation);
            assert!(fixture.detach().is_empty());
        }
        fixture.install(SECOND);
        fixture.unchanged_settings();
        fixture.apply(&held);
        fixture.unchanged_settings();
        assert_eq!(fixture.sends(), 2);
        assert_eq!(fixture.title(), "Last good");
        assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
        fixture.manual();
        fixture.reply(2, 200, &listing("Next manual", None), None);
        assert_eq!(fixture.title(), "Next manual");
    }
}

#[test]
fn changed_scope_or_account_drops_interrupted_work_and_old_references() {
    for replace_account in [false, true] {
        let mut fixture = Fixture::new();
        fixture.seed();
        let reference = fixture.dashboard.checkpoint().last_good.unwrap().rows[0]
            .reference
            .clone()
            .unwrap();
        fixture.manual();
        fixture.refresh(FIRST, INITIAL, true);
        let held = fixture.response(1, 200, &listing("Old", Some("next")), None);
        assert!(fixture.detach().is_empty());

        let new_generation = if replace_account {
            fixture.dashboard.retire_account(
                FIRST.session,
                &mut fixture.scheduler,
                &mut fixture.reads,
            );
            fixture.scheduler.retire(FIRST.session);
            fixture.install(OTHER);
            REPLACED
        } else {
            fixture.install(SECOND);
            CHANGED
        };
        fixture.configure(new_generation, DashboardCategory::ReviewRequested, 60, None);
        assert_eq!(fixture.sends(), 3);
        assert_eq!(fixture.dashboard.checkpoint().revision, 0);
        assert_eq!(
            fixture.dashboard.checkpoint().generation,
            Some(new_generation)
        );
        assert!(fixture.dashboard.checkpoint().last_good.is_none());
        assert_eq!(
            fixture.dashboard.catalog().resolve(INITIAL, &reference),
            Err(CatalogError::ExpiredReference)
        );
        fixture.apply(&held);
        assert_eq!(fixture.sends(), 3);
        fixture.reply(2, 200, &listing("New scope", None), None);
        assert_eq!(fixture.title(), "New scope");
        assert_eq!(fixture.sends(), 3);
    }
}

#[test]
fn a_new_helper_starts_with_a_fresh_checkpoint_even_with_an_equivalent_account() {
    let mut old = Fixture::new();
    old.seed();
    old.manual();
    let reference = old.dashboard.checkpoint().last_good.unwrap().rows[0]
        .reference
        .clone()
        .unwrap();
    let held = old.response(1, 200, &listing("Held", Some("next")), None);
    assert!(old.detach().is_empty());
    let mut fresh = Fixture::new();
    fresh.dashboard = dashboard(HELPER + 1);
    fresh.install(SECOND);
    fresh.apply(&held);
    assert_eq!(fresh.sends(), 0);
    assert_eq!(fresh.dashboard.checkpoint().incarnation, HELPER + 1);
    assert!(fresh.dashboard.checkpoint().last_good.is_none());
    fresh.unchanged_settings();
    fresh.apply(&held);
    assert_eq!(fresh.sends(), 1);
    fresh.reply(0, 200, &listing("New helper", None), None);
    assert_eq!(fresh.title(), "New helper");
    assert_eq!(
        fresh.dashboard.catalog().resolve(INITIAL, &reference),
        Err(CatalogError::ExpiredReference)
    );
    assert_eq!(fresh.sends(), 1);
}

#[test]
fn ordinary_overlap_coalesces_and_an_idle_confirmed_mutation_starts_one_listing() {
    let mut fixture = Fixture::new();
    fixture.seed();
    let deadline = fixture.scheduler.deadline(Timeline::Dashboard);
    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(FIRST, INITIAL, false);
    fixture.reply(1, 200, &listing("Ordinary refresh", None), None);
    assert_eq!(fixture.title(), "Ordinary refresh");
    assert_eq!(fixture.sends(), 2);

    fixture.refresh(FIRST, INITIAL, true);
    fixture.refresh(FIRST, INITIAL, false);
    fixture.reply(2, 200, &listing("After mutation", None), None);
    assert_eq!(fixture.title(), "After mutation");
    assert_eq!(fixture.sends(), 3);
    assert_eq!(fixture.scheduler.deadline(Timeline::Dashboard), deadline);
}

#[test]
fn overlapping_confirmed_mutations_queue_one_follow_on_without_publishing_the_older_result() {
    let mut fixture = Fixture::new();
    fixture.seed();
    let original = fixture.dashboard.checkpoint().last_good.unwrap().clone();
    let deadline = fixture.scheduler.deadline(Timeline::Dashboard);
    fixture.refresh(FIRST, INITIAL, false);
    let revision = fixture.dashboard.checkpoint().revision;
    for _ in 0..3 {
        fixture.refresh(FIRST, INITIAL, true);
        fixture.refresh(FIRST, INITIAL, false);
    }
    assert_eq!(fixture.sends(), 2);
    fixture.reply(1, 200, &listing("Old first page", Some("next")), None);
    fixture.refresh(FIRST, INITIAL, true);
    let terminal = fixture.response(2, 200, &listing("Old terminal", None), None);
    assert_eq!(terminal.len(), 1);
    fixture.apply(&terminal);
    fixture.apply(&terminal);
    assert_eq!(fixture.sends(), 4);
    {
        let wire = fixture.wire.borrow();
        assert!(wire.sent[1].2 == wire.sent[3].2);
        assert_eq!(wire.sent[3].1.lease(), Some(FIRST.lease));
    }
    let loading = fixture.dashboard.checkpoint();
    assert_eq!(loading.revision, revision);
    assert_eq!(loading.status, &Status::Loading);
    assert_eq!(loading.last_good, Some(&original));
    fixture.refresh(FIRST, INITIAL, false);
    fixture.reply(3, 200, &listing("Confirmed changes", None), None);
    assert_eq!(fixture.title(), "Confirmed changes");
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.dashboard.checkpoint().revision, revision + 1);
    assert_eq!(fixture.scheduler.deadline(Timeline::Dashboard), deadline);
}

#[test]
fn a_current_queued_mutation_survives_cancellation_or_failure_of_the_listing_it_superseded() {
    for failure in [None, Some(502)] {
        let mut fixture = Fixture::new();
        fixture.seed();
        let current = fixture.manual();
        let revision = fixture.dashboard.checkpoint().revision;
        fixture.refresh(FIRST, INITIAL, true);

        if let Some(status) = failure {
            fixture.reply(1, status, "", None);
        } else {
            let held = fixture.response(1, 200, &listing("Canceled page", Some("next")), None);
            fixture.cancel(current);
            assert_eq!(fixture.sends(), 2);
            fixture.apply(&held);
        }
        assert_eq!(fixture.sends(), 3);
        assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
        assert_eq!(fixture.dashboard.checkpoint().revision, revision);
        assert_eq!(fixture.title(), "Last good");
        fixture.reply(2, 200, &listing("After mutation", None), None);
        assert_eq!(fixture.title(), "After mutation");
        assert_eq!(fixture.sends(), 3);
    }
}

#[test]
fn mutation_confirmed_after_cancellation_queues_while_the_buffered_page_drains() {
    let mut fixture = Fixture::new();
    fixture.seed();
    let canceled = fixture.manual();
    let revision = fixture.dashboard.checkpoint().revision;
    let deadline = fixture.scheduler.deadline(Timeline::Dashboard);
    let buffered = fixture.response(1, 200, &listing("Canceled page", Some("next")), None);
    assert_eq!(buffered.len(), 1);
    fixture.cancel(canceled);
    assert!(!fixture.scheduler.is_active(canceled));
    assert!(fixture.scheduler.is_pending(canceled));
    fixture.refresh(FIRST, INITIAL, true);
    fixture.refresh(FIRST, INITIAL, true);
    assert_eq!(fixture.sends(), 2);

    fixture.apply(&buffered);
    fixture.apply(&buffered);
    assert!(!fixture.scheduler.is_pending(canceled));
    assert_eq!(fixture.sends(), 3);
    {
        let wire = fixture.wire.borrow();
        assert!(wire.sent[1].2 == wire.sent[2].2);
    }
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
    assert_eq!(fixture.title(), "Last good");
    fixture.reply(2, 200, &listing("After canceled listing", None), None);
    fixture.apply(&buffered);
    assert_eq!(fixture.title(), "After canceled listing");
    assert_eq!(fixture.sends(), 3);
    assert_eq!(fixture.scheduler.deadline(Timeline::Dashboard), deadline);
}

#[test]
fn a_queued_mutation_still_obeys_coordinator_throttle_eligibility() {
    let mut fixture = Fixture::new();
    fixture.seed();
    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(FIRST, INITIAL, true);
    let limit = RateLimit {
        kind: LimitKind::Primary,
        status: 403,
        resource: Some("graphql".into()),
        retry_at: seconds(61),
    };
    fixture.reply(1, 403, "", Some(limit.clone()));
    assert_eq!(fixture.sends(), 2);
    assert_eq!(
        fixture.dashboard.checkpoint().status,
        &Status::Throttled(limit)
    );
    assert_eq!(fixture.title(), "Last good");
    assert_eq!(
        fixture.scheduler.deadline(Timeline::Dashboard),
        Some(seconds(60))
    );
    fixture.wake(60);
    assert_eq!(fixture.sends(), 2);
    fixture.wake(120);
    assert_eq!(fixture.sends(), 3);
    fixture.reply(2, 200, &listing("After eligibility", None), None);
    assert_eq!(fixture.title(), "After eligibility");
}

#[test]
fn foreign_peer_generation_and_retired_read_scope_cannot_queue_or_start_extra_reads() {
    let mut fixture = Fixture::new();
    fixture.seed();
    fixture.refresh(SECOND, INITIAL, true);
    fixture.refresh(FIRST, CHANGED, true);
    fixture.refresh(OTHER, REPLACED, true);
    assert_eq!(fixture.sends(), 1);
    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(SECOND, INITIAL, true);
    fixture.refresh(FIRST, CHANGED, true);
    fixture.refresh(
        FIRST,
        DashboardGeneration {
            epoch: 0,
            ..INITIAL
        },
        true,
    );
    fixture.reply(1, 200, &listing("Current listing", None), None);
    assert_eq!(fixture.title(), "Current listing");
    assert_eq!(fixture.sends(), 2);

    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(FIRST, INITIAL, true);
    let retired = fixture.reads.invalidate_partition(Partition::Authenticated);
    assert_eq!(retired.len(), 1);
    fixture.apply(&retired);
    assert_eq!(fixture.sends(), 3);
    assert_eq!(fixture.dashboard.checkpoint().status, &Status::Loading);
    assert_eq!(fixture.title(), "Current listing");
    fixture.refresh(FIRST, INITIAL, false);
    fixture.reply(3, 200, &listing("New read scope", None), None);
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.title(), "New read scope");
}

#[test]
fn the_interrupted_checkpoint_absorbs_a_mutation_refresh_during_peer_replacement() {
    let mut fixture = Fixture::new();
    fixture.seed();
    fixture.refresh(FIRST, INITIAL, false);
    fixture.refresh(FIRST, INITIAL, true);
    let revision = fixture.dashboard.checkpoint().revision;
    let held = fixture.response(1, 200, &listing("Held", Some("next")), None);
    assert!(fixture.detach().is_empty());
    fixture.install(SECOND);
    fixture.refresh(SECOND, INITIAL, true);
    fixture.unchanged_settings();
    fixture.refresh(SECOND, INITIAL, true);
    fixture.wake(60);
    assert_eq!(fixture.sends(), 2);

    fixture.apply(&held);
    fixture.apply(&held);
    assert_eq!(fixture.sends(), 3);
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    assert_eq!(fixture.title(), "Last good");
    assert_eq!(fixture.wire.borrow().sent[2].1.lease(), Some(SECOND.lease));
    fixture.reply(2, 200, &listing("Resumed", None), None);
    assert_eq!(fixture.sends(), 3);
    assert_eq!(fixture.title(), "Resumed");
    assert_eq!(
        fixture.scheduler.deadline(Timeline::Dashboard),
        Some(seconds(120))
    );
}

#[test]
fn a_mutation_confirmed_during_the_resumed_listing_queues_a_new_follow_on() {
    let mut fixture = Fixture::new();
    fixture.seed();
    fixture.refresh(FIRST, INITIAL, false);
    let retired = fixture.detach();
    fixture.apply(&retired);
    fixture.install(SECOND);
    fixture.unchanged_settings();
    assert_eq!(fixture.sends(), 3);
    let revision = fixture.dashboard.checkpoint().revision;

    fixture.refresh(SECOND, INITIAL, true);
    fixture.reply(2, 200, &listing("Resumed before mutation", None), None);
    assert_eq!(fixture.sends(), 4);
    assert_eq!(fixture.dashboard.checkpoint().revision, revision);
    assert_eq!(fixture.title(), "Last good");
    fixture.reply(3, 200, &listing("Mutated after resume", None), None);
    assert_eq!(fixture.title(), "Mutated after resume");
    assert_eq!(fixture.sends(), 4);
}
