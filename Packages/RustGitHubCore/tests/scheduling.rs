use gh_rust_github_core::reads::SessionIdentity;
use gh_rust_github_core::reads::{
    AttemptId, CacheHeaders, Clock, CredentialScope, LeaseId, LimitKind, Origin, Partition,
    RateLimit, ReadCoordinator, ReadError, ReadKind, ReadPolicy, ReadRequest, ReadScope, Response,
    Transport, Validator,
};
use gh_rust_github_core::scheduling::{Configuration, Effect, Operation, Scheduler, Timeline};
use std::cell::{Cell, RefCell};
use std::time::Duration;

const PEER: CredentialScope = CredentialScope {
    session: SessionIdentity(1),
    lease: LeaseId(1),
};
const RECONNECTED: CredentialScope = CredentialScope {
    lease: LeaseId(2),
    ..PEER
};
const REPLACEMENT: CredentialScope = CredentialScope {
    session: SessionIdentity(2),
    lease: LeaseId(3),
};
const SETTINGS: Configuration = Configuration {
    dashboard_scope: 10,
    notification_scope: Some(20),
    interval_seconds: 60,
};

fn seconds(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn scheduler() -> Scheduler {
    let mut scheduler = Scheduler::default();
    assert!(scheduler.install(PEER).is_empty());
    scheduler
}

fn started(effect: Effect, timeline: Timeline, scope: u128) -> Operation {
    let Effect::Start(operation) = effect else {
        panic!("expected a start, got {effect:?}")
    };
    assert_eq!(operation.timeline(), timeline);
    assert_eq!(operation.scope(), scope);
    operation
}

fn initial(scheduler: &mut Scheduler) -> (Operation, Operation) {
    let effects = scheduler.configure(PEER, SETTINGS, Duration::ZERO);
    let &[dashboard, notifications] = effects.as_slice() else {
        panic!("expected two starts")
    };
    (
        started(dashboard, Timeline::Dashboard, 10),
        started(notifications, Timeline::Notifications, 20),
    )
}

fn deadlines(scheduler: &Scheduler) -> (Option<Duration>, Option<Duration>) {
    (
        scheduler.deadline(Timeline::Dashboard),
        scheduler.deadline(Timeline::Notifications),
    )
}

#[test]
fn scope_edits_restart_only_the_affected_timeline_and_fence_late_results() {
    let mut scheduler = scheduler();
    let (dashboard, first_notifications) = initial(&mut scheduler);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(60)), Some(seconds(60)))
    );

    let settings = Configuration {
        notification_scope: Some(21),
        ..SETTINGS
    };
    let effects = scheduler.configure(PEER, settings, seconds(10));
    assert_eq!(effects.len(), 2);
    assert_eq!(effects[0], Effect::Cancel(first_notifications));
    let notifications = started(effects[1], Timeline::Notifications, 21);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(60)), Some(seconds(70)))
    );
    assert!(!scheduler.finish(first_notifications));
    assert!(scheduler.finish(dashboard));

    let held = started(
        scheduler.refresh_dashboard(PEER, 10).unwrap(),
        Timeline::Dashboard,
        10,
    );
    let settings = Configuration {
        dashboard_scope: 11,
        ..settings
    };
    let effects = scheduler.configure(PEER, settings, seconds(20));
    assert_eq!(effects.len(), 2);
    assert_eq!(effects[0], Effect::Cancel(held));
    let replacement = started(effects[1], Timeline::Dashboard, 11);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(80)), Some(seconds(70)))
    );
    assert_eq!(scheduler.refresh_dashboard(PEER, 10), None);
    assert!(!scheduler.finish(held));
    assert!(scheduler.finish(notifications));
    assert!(scheduler.finish(replacement));
}

#[test]
fn interval_edits_keep_a_held_listing_and_tick_an_idle_dashboard_immediately() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    let settings = Configuration {
        interval_seconds: 30,
        ..SETTINGS
    };
    let effects = scheduler.configure(PEER, settings, seconds(10));
    assert_eq!(effects.len(), 2);
    assert_eq!(effects[0], Effect::Cancel(notifications));
    let retimed_notifications = started(effects[1], Timeline::Notifications, 20);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(40)), Some(seconds(40)))
    );
    assert!(scheduler.finish(dashboard));
    assert!(!scheduler.finish(notifications));
    assert!(scheduler.finish(retimed_notifications));
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(39)), None);

    let next = started(
        scheduler.wake(Timeline::Dashboard, seconds(40)).unwrap(),
        Timeline::Dashboard,
        10,
    );
    assert!(scheduler.finish(next));
    let settings = Configuration {
        interval_seconds: 45,
        ..settings
    };
    let effects = scheduler.configure(PEER, settings, seconds(41));
    assert_eq!(effects.len(), 2);
    started(effects[0], Timeline::Dashboard, 10);
    started(effects[1], Timeline::Notifications, 20);
    for timeline in [Timeline::Dashboard, Timeline::Notifications] {
        assert_eq!(scheduler.wake(timeline, seconds(70)), None);
    }
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(86)), Some(seconds(86)))
    );
}

#[test]
fn late_wakes_skip_missed_ticks_and_busy_ticks_leave_no_queued_poll() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    assert!(scheduler.finish(notifications));
    assert_eq!(scheduler.refresh_dashboard(PEER, 10), None);
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(60)), None);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(120)), Some(seconds(60)))
    );
    let notification_poll = started(
        scheduler
            .wake(Timeline::Notifications, seconds(240))
            .unwrap(),
        Timeline::Notifications,
        20,
    );
    assert_eq!(scheduler.wake(Timeline::Notifications, seconds(240)), None);
    assert_eq!(scheduler.wake(Timeline::Notifications, seconds(300)), None);
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(300)), None);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(360)), Some(seconds(360)))
    );
    assert!(scheduler.finish(notification_poll));
    assert!(scheduler.finish(dashboard));
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(300)), None);
    assert_eq!(scheduler.wake(Timeline::Notifications, seconds(359)), None);
    let manual = started(
        scheduler.refresh_dashboard(PEER, 10).unwrap(),
        Timeline::Dashboard,
        10,
    );
    assert!(scheduler.finish(manual));
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(360)), Some(seconds(360)))
    );
    assert!(scheduler.wake(Timeline::Dashboard, seconds(360)).is_some());
    assert!(
        scheduler
            .wake(Timeline::Notifications, seconds(360))
            .is_some()
    );
}

#[test]
fn same_scope_reconfiguration_and_healthy_reconnect_are_quiet() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    assert!(scheduler.configure(PEER, SETTINGS, seconds(20)).is_empty());
    assert!(scheduler.finish(dashboard));
    assert!(scheduler.finish(notifications));
    assert!(scheduler.detach(PEER).is_empty());
    assert!(scheduler.install(RECONNECTED).is_empty());
    assert!(
        scheduler
            .configure(RECONNECTED, SETTINGS, seconds(30))
            .is_empty()
    );
    assert!(scheduler.detach(PEER).is_empty());
    assert!(
        scheduler
            .configure(
                PEER,
                Configuration {
                    interval_seconds: 15,
                    ..SETTINGS
                },
                seconds(31)
            )
            .is_empty()
    );
    assert_eq!(scheduler.refresh_dashboard(PEER, 10), None);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(60)), Some(seconds(60)))
    );
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(59)), None);
    let next = started(
        scheduler.wake(Timeline::Dashboard, seconds(60)).unwrap(),
        Timeline::Dashboard,
        10,
    );
    assert_eq!(next.credential(), RECONNECTED);
}

#[test]
fn detached_wake_keeps_cadence_and_waits_for_cancelled_work_to_finish() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    assert_eq!(
        scheduler.detach(PEER),
        [Effect::Cancel(dashboard), Effect::Cancel(notifications)]
    );
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(60)), None);
    assert_eq!(scheduler.wake(Timeline::Notifications, seconds(61)), None);
    assert!(scheduler.install(RECONNECTED).is_empty());
    assert!(
        scheduler
            .configure(RECONNECTED, SETTINGS, seconds(70))
            .is_empty()
    );
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(120)), Some(seconds(121)))
    );
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(120)), None);
    assert!(!scheduler.finish(dashboard));
    assert!(!scheduler.finish(notifications));
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(120)), None);
    assert!(
        scheduler
            .wake(Timeline::Notifications, seconds(121))
            .is_some()
    );
    assert!(scheduler.wake(Timeline::Dashboard, seconds(180)).is_some());
}

#[test]
fn explicit_cancellation_is_idempotent_and_terminal_completion_releases_the_slot() {
    let mut scheduler = scheduler();
    let (dashboard, notification) = initial(&mut scheduler);
    assert_eq!(scheduler.cancel(dashboard), Some(Effect::Cancel(dashboard)));
    assert_eq!(scheduler.cancel(dashboard), None);
    assert_eq!(scheduler.refresh_dashboard(PEER, 10), None);
    assert!(!scheduler.finish(dashboard));
    let fresh = started(
        scheduler.refresh_dashboard(PEER, 10).unwrap(),
        Timeline::Dashboard,
        10,
    );
    assert_ne!(fresh, dashboard);
    assert_eq!(scheduler.cancel(dashboard), None);
    assert!(!scheduler.finish(dashboard));
    assert!(scheduler.finish(fresh));
    assert!(scheduler.finish(notification));
}

#[test]
fn empty_notifications_disarm_and_readding_starts_a_fresh_poll() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    let removed = Configuration {
        notification_scope: None,
        ..SETTINGS
    };
    assert_eq!(
        scheduler.configure(PEER, removed, seconds(10)),
        [Effect::Cancel(notifications)]
    );
    assert_eq!(deadlines(&scheduler), (Some(seconds(60)), None));
    assert_eq!(scheduler.wake(Timeline::Notifications, seconds(60)), None);

    let effects = scheduler.configure(PEER, SETTINGS, seconds(70));
    assert_eq!(effects.len(), 1);
    let readded = started(effects[0], Timeline::Notifications, 20);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(60)), Some(seconds(130)))
    );
    assert!(!scheduler.finish(notifications));
    assert!(scheduler.finish(readded));
    assert!(scheduler.finish(dashboard));
}

#[test]
fn account_replacement_and_detached_retirement_disarm_both_schedules() {
    let mut scheduler = scheduler();
    let (dashboard, notifications) = initial(&mut scheduler);
    assert_eq!(
        scheduler.install(REPLACEMENT),
        [Effect::Cancel(dashboard), Effect::Cancel(notifications)]
    );
    assert_eq!(deadlines(&scheduler), (None, None));
    let effects = scheduler.configure(REPLACEMENT, SETTINGS, seconds(40));
    assert_eq!(effects.len(), 2);
    let next = started(effects[0], Timeline::Dashboard, 10);
    assert_eq!(next.credential(), REPLACEMENT);
    assert!(scheduler.retire(PEER.session).is_empty());
    assert!(!scheduler.finish(dashboard));
    assert!(!scheduler.finish(notifications));
    assert!(scheduler.finish(next));

    let notification = started(effects[1], Timeline::Notifications, 20);
    assert_eq!(
        scheduler.detach(REPLACEMENT),
        [Effect::Cancel(notification)]
    );
    assert!(scheduler.retire(REPLACEMENT.session).is_empty());
    assert!(!scheduler.finish(notification));
    assert_eq!(deadlines(&scheduler), (None, None));
    assert_eq!(scheduler.wake(Timeline::Dashboard, seconds(100)), None);
}

#[test]
fn cadence_uses_clamped_settings_and_preserves_subsecond_time() {
    let mut scheduler = scheduler();
    let settings = Configuration {
        interval_seconds: -1,
        ..SETTINGS
    };
    let start = Duration::from_millis(250);
    assert_eq!(scheduler.configure(PEER, settings, start).len(), 2);
    assert_eq!(
        scheduler.deadline(Timeline::Dashboard),
        Some(start + seconds(15))
    );
    let same_effective_settings = Configuration {
        interval_seconds: 15,
        ..settings
    };
    assert!(
        scheduler
            .configure(PEER, same_effective_settings, seconds(1))
            .is_empty()
    );
    let long_interval = Configuration {
        interval_seconds: i64::MAX,
        ..settings
    };
    scheduler.configure(PEER, long_interval, seconds(2));
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(902)), Some(seconds(902)))
    );
}

struct FixtureClock<'a>(&'a Cell<Duration>);

impl Clock for FixtureClock<'_> {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

struct FixtureTransport<'a>(&'a RefCell<Vec<AttemptId>>);

impl Transport for FixtureTransport<'_> {
    fn send(&mut self, attempt: AttemptId, _: ReadScope, _: &ReadRequest, _: Option<&Validator>) {
        self.0.borrow_mut().push(attempt);
    }

    fn cancel(&mut self, _: AttemptId) {}
}

#[test]
fn shared_read_coordinator_owns_wire_admission_without_retiming_either_schedule() {
    let now = Cell::new(Duration::ZERO);
    let attempts = RefCell::new(Vec::new());
    let mut coordinator = ReadCoordinator::new(
        FixtureClock(&now),
        FixtureTransport(&attempts),
        ReadPolicy::STANDARD,
    );
    let dashboard_request = ReadRequest::new(
        Origin::new("https", "api.github.test", None),
        "/graphql",
        "graphql",
        ReadKind::GraphQl,
        Some(b"{viewer{login}}".to_vec()),
    );
    let notification_request = ReadRequest::new(
        Origin::new("https", "api.github.test", None),
        "/repos/example/project/pulls",
        "core",
        ReadKind::Rest,
        None,
    );
    let mut scheduler = scheduler();
    coordinator.install_credentials(PEER).unwrap();
    let (dashboard, notifications) = initial(&mut scheduler);
    let scope = coordinator.scope(Partition::Authenticated).unwrap();
    coordinator
        .subscribe(scope, dashboard_request.clone())
        .unwrap();
    let attempt = attempts.borrow()[0];
    let limit = RateLimit {
        kind: LimitKind::Secondary,
        status: 429,
        resource: None,
        retry_at: seconds(120),
    };
    let result = coordinator.complete(
        attempt,
        Ok(Response {
            status: 429,
            body: Vec::new(),
            cache: CacheHeaders::default(),
            rate_limit: Some(limit.clone()),
        }),
    );
    assert_eq!(result[0].result, Err(ReadError::RateLimited(limit.clone())));
    assert!(scheduler.finish(dashboard));
    assert_eq!(
        coordinator.subscribe(scope, notification_request.clone()),
        Err(ReadError::RateLimited(limit.clone()))
    );
    assert!(scheduler.finish(notifications));
    assert_eq!(attempts.borrow().len(), 1);

    assert!(scheduler.detach(PEER).is_empty());
    assert!(coordinator.detach_credentials(PEER).is_empty());
    coordinator.install_credentials(RECONNECTED).unwrap();
    assert!(scheduler.install(RECONNECTED).is_empty());
    assert!(
        scheduler
            .configure(RECONNECTED, SETTINGS, seconds(20))
            .is_empty()
    );
    for timeline in [Timeline::Dashboard, Timeline::Notifications] {
        assert_eq!(scheduler.wake(timeline, seconds(59)), None);
    }
    assert_eq!(attempts.borrow().len(), 1);

    now.set(seconds(60));
    let scope = coordinator.scope(Partition::Authenticated).unwrap();
    for (timeline, configured_scope, request) in [
        (Timeline::Dashboard, 10, dashboard_request.clone()),
        (Timeline::Notifications, 20, notification_request.clone()),
    ] {
        let operation = started(
            scheduler.wake(timeline, now.get()).unwrap(),
            timeline,
            configured_scope,
        );
        assert_eq!(
            coordinator.subscribe(scope, request),
            Err(ReadError::RateLimited(limit.clone()))
        );
        assert!(scheduler.finish(operation));
    }
    assert_eq!(attempts.borrow().len(), 1);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(120)), Some(seconds(120)))
    );

    now.set(seconds(120));
    for (timeline, configured_scope, request) in [
        (Timeline::Dashboard, 10, dashboard_request),
        (Timeline::Notifications, 20, notification_request),
    ] {
        let operation = started(
            scheduler.wake(timeline, now.get()).unwrap(),
            timeline,
            configured_scope,
        );
        assert_eq!(operation.credential(), RECONNECTED);
        coordinator.subscribe(scope, request).unwrap();
        assert_eq!(scheduler.wake(timeline, now.get()), None);
    }
    assert_eq!(attempts.borrow().len(), 3);
    assert_eq!(
        deadlines(&scheduler),
        (Some(seconds(180)), Some(seconds(180)))
    );
}
