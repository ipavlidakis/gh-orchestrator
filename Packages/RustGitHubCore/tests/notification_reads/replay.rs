use super::*;
use gh_rust_github_core::notifications::replay::{
    Applied, Cursor, Delivery, Feed, Occurrence, Peer, Replay, ScheduledPoll, ScopeGeneration,
};
use gh_rust_github_core::scheduling::{Configuration, Effect, Operation, Scheduler, Timeline};

const INCARNATION: u128 = 101;
const CREATION: Trigger = Trigger::PullRequestCreated;
const LEASE_2: CredentialScope = CredentialScope {
    lease: LeaseId(2),
    ..PEER
};
const NEW_ACCOUNT: CredentialScope = CredentialScope {
    session: SessionIdentity(2),
    lease: LeaseId(3),
};
const INITIAL: ScopeGeneration = scope(PEER, 3, 10);
const CHANGED: ScopeGeneration = scope(PEER, 4, 20);
const REPLACED: ScopeGeneration = scope(NEW_ACCOUNT, 5, 10);

const fn scope(credential: CredentialScope, epoch: u64, configuration: u128) -> ScopeGeneration {
    ScopeGeneration {
        generation: Generation {
            account: credential.session,
            epoch,
        },
        configuration,
    }
}

fn peer(credential: CredentialScope) -> Peer {
    Peer {
        incarnation: INCARNATION,
        credential,
    }
}

fn checkpoint(scope: ScopeGeneration, revision: u64) -> Cursor {
    Cursor {
        incarnation: INCARNATION,
        scope,
        revision,
    }
}

fn settings() -> Subscriptions {
    Subscriptions::new([Settings {
        repository: REPO.into(),
        triggers: BTreeSet::from([CREATION]),
        ..Settings::default()
    }])
}

fn configuration(scope: ScopeGeneration, dashboard_scope: u128) -> Configuration {
    Configuration {
        dashboard_scope,
        notification_scope: Some(scope.configuration),
        interval_seconds: 60,
    }
}

struct Live {
    fixture: Fixture,
    scheduler: Scheduler,
    feed: Feed,
    credential: CredentialScope,
    scope: ScopeGeneration,
}

impl Live {
    fn new(limit: usize) -> Self {
        let mut live = Self {
            fixture: Fixture::new(),
            scheduler: Scheduler::default(),
            feed: Feed::new(INCARNATION, limit),
            credential: PEER,
            scope: INITIAL,
        };
        assert!(live.scheduler.install(PEER).is_empty());
        live.feed.install(PEER);
        live
    }

    fn configure(&mut self, scope: ScopeGeneration) -> Operation {
        assert!(
            self.feed
                .configure(self.credential, scope, settings(), &BTreeSet::new())
        );
        self.scope = scope;
        let effects = self.scheduler.configure(
            self.credential,
            configuration(scope, 99),
            self.fixture.time.get(),
        );
        for effect in effects {
            if let Effect::Start(operation) = effect {
                if operation.timeline() == Timeline::Notifications {
                    return operation;
                }
                assert!(self.scheduler.finish(operation));
            }
        }
        panic!("no notification start");
    }

    fn start(&mut self, operation: Operation) -> ScheduledPoll {
        self.try_start(operation).unwrap()
    }

    fn try_start(&mut self, operation: Operation) -> Result<ScheduledPoll, ReadError> {
        self.feed.start_poll(
            operation,
            &self.scheduler,
            self.scope,
            endpoints(),
            [selected(REPO, [CREATION])],
            &mut self.fixture.reads,
        )
    }

    fn wake(&mut self) -> Operation {
        let now = self.fixture.time.get() + Duration::from_secs(60);
        self.fixture.time.set(now);
        let Effect::Start(operation) = self.scheduler.wake(Timeline::Notifications, now).unwrap()
        else {
            panic!("wake must start the poll");
        };
        operation
    }

    fn response(&mut self, index: usize, numbers: &[i64]) -> Completion {
        let rows = numbers
            .iter()
            .map(|&number| row(number, ""))
            .collect::<Vec<_>>()
            .join(",");
        let mut completions =
            self.fixture
                .complete(index, 200, &listing(&rows, numbers.len(), None, ""));
        assert_eq!(completions.len(), 1);
        completions.pop().unwrap()
    }

    fn complete(
        &mut self,
        poll: &mut ScheduledPoll,
        completion: &Completion,
    ) -> Result<(), ReadError> {
        poll.complete(
            &self.feed,
            &mut self.scheduler,
            &mut self.fixture.reads,
            completion,
            &Fields,
        )
    }

    fn finish(&mut self, poll: &mut ScheduledPoll) -> Result<bool, ReadError> {
        poll.finish(&mut self.feed, &mut self.scheduler, &mut self.fixture.reads)
    }

    fn run(&mut self, operation: Operation, numbers: &[i64]) {
        let index = self.fixture.sends();
        let mut poll = self.start(operation);
        assert!(!self.finish(&mut poll).unwrap());
        let completion = self.response(index, numbers);
        self.complete(&mut poll, &completion).unwrap();
        assert!(self.finish(&mut poll).unwrap());
        assert!(!self.finish(&mut poll).unwrap());
    }

    fn poll(&mut self, numbers: &[i64]) {
        let operation = self.wake();
        self.run(operation, numbers);
    }

    fn fresh_or_next(&self, after: Option<Cursor>) -> Delivery {
        self.feed.delivery(peer(self.credential), after).unwrap()
    }

    fn apply(&self, replay: &mut Replay) -> Applied {
        let peer = peer(self.credential);
        replay.apply(peer, peer, self.fresh_or_next(replay.cursor()))
    }

    fn replace_lease(&mut self, credential: CredentialScope) {
        self.feed.detach(self.credential);
        self.scheduler.detach(self.credential);
        self.fixture.reads.detach_credentials(self.credential);
        self.credential = credential;
        self.fixture.reads.install_credentials(credential).unwrap();
        self.scheduler.install(credential);
        self.feed.install(credential);
    }
}

fn events(delivery: Delivery) -> Vec<Occurrence> {
    let Delivery::Events(events) = delivery else {
        panic!("expected event batch")
    };
    events
}

#[test]
fn caps_batches_at_three_and_advances_each_consumer_independently() {
    let mut live = Live::new(64);
    let initial = live.configure(INITIAL);
    let mut continuing = Replay::default();
    assert_eq!(live.apply(&mut continuing), Applied::Changed(vec![]));
    live.run(initial, &[1]);
    assert_eq!(live.apply(&mut continuing), Applied::Kept);
    live.poll(&[1, 2, 3, 4, 5, 6]);

    let batch = events(live.fresh_or_next(continuing.cursor()));
    assert_eq!(
        batch
            .iter()
            .map(|item| (item.cursor.revision, item.event.pull_request_number))
            .collect::<Vec<_>>(),
        [(1, 2), (2, 3), (3, 4)]
    );
    assert_eq!(live.apply(&mut continuing), Applied::Changed(batch.clone()));
    assert_eq!(continuing.cursor(), Some(checkpoint(INITIAL, 3)));
    assert_eq!(
        continuing.apply(peer(PEER), peer(PEER), Delivery::Events(batch)),
        Applied::Kept
    );
    let second = events(live.fresh_or_next(continuing.cursor()));
    assert_eq!(
        second
            .iter()
            .map(|item| item.cursor.revision)
            .collect::<Vec<_>>(),
        [4, 5]
    );
    assert_eq!(live.apply(&mut continuing), Applied::Changed(second));
    assert_eq!(live.apply(&mut continuing), Applied::Kept);

    let mut fresh = Replay::default();
    assert_eq!(live.apply(&mut fresh), Applied::Changed(vec![]));
    assert_eq!(fresh.cursor(), Some(checkpoint(INITIAL, 5)));
    assert_eq!(live.fixture.sends(), 2);
}

#[test]
fn history_overflow_and_future_cursors_yield_quiet_snapshots() {
    for (limit, retained) in [(0, 1), (2, 2), (usize::MAX, 64)] {
        let mut live = Live::new(limit);
        let start = live.configure(INITIAL);
        live.run(start, &[]);
        for _ in 0..=retained {
            live.poll(&[1]);
            live.poll(&[]);
        }
        let latest = retained + 1;
        let current = Delivery::Snapshot(checkpoint(INITIAL, latest));
        assert_eq!(live.fresh_or_next(None), current);
        assert_eq!(live.fresh_or_next(Some(checkpoint(INITIAL, 0))), current);
        assert_eq!(
            live.fresh_or_next(Some(checkpoint(INITIAL, latest + 1))),
            current
        );

        let kept = events(live.fresh_or_next(Some(checkpoint(INITIAL, 1))));
        assert_eq!(kept.len(), retained.min(3) as usize);
        assert_eq!(kept[0].cursor.revision, 2);
        if kept.len() >= 2 {
            // Legitimate repeats have different revisions even when the evaluator ID matches.
            assert_ne!(kept[0].cursor, kept[1].cursor);
            assert_eq!(kept[0].event.id(), kept[1].event.id());
        }
    }
}

#[test]
fn settings_restart_revision_and_continue_only_when_the_new_epoch_has_its_first_occurrence() {
    let mut live = Live::new(2);
    let initial = live.configure(INITIAL);
    live.run(initial, &[1]);
    let mut continuing = Replay::default();
    assert_eq!(live.apply(&mut continuing), Applied::Changed(vec![]));
    live.poll(&[1, 2]);
    let old_batch = events(live.fresh_or_next(continuing.cursor()));
    let old_cursor = continuing.cursor();

    let changed = live.configure(CHANGED);
    assert_eq!(
        live.fresh_or_next(old_cursor),
        Delivery::Snapshot(checkpoint(CHANGED, 0))
    );
    assert!(
        !live
            .feed
            .configure(PEER, INITIAL, settings(), &BTreeSet::new())
    );
    live.run(changed, &[1, 2, 3]);
    assert_eq!(
        live.fresh_or_next(None),
        Delivery::Snapshot(checkpoint(CHANGED, 1))
    );
    assert_eq!(
        live.fresh_or_next(old_cursor),
        Delivery::Snapshot(checkpoint(CHANGED, 0))
    );
    assert_eq!(live.apply(&mut continuing), Applied::Changed(vec![]));
    assert_eq!(
        continuing.apply(peer(PEER), peer(PEER), Delivery::Events(old_batch)),
        Applied::Kept
    );
    let changes = events(live.fresh_or_next(continuing.cursor()));
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].event.pull_request_number, 3);
    assert_eq!(live.apply(&mut continuing), Applied::Changed(changes));

    let dashboard_change =
        live.scheduler
            .configure(PEER, configuration(CHANGED, 100), live.fixture.time.get());
    assert_eq!(dashboard_change.len(), 1);
    assert!(
        matches!(dashboard_change[0], Effect::Start(work) if work.timeline() == Timeline::Dashboard)
    );
    assert_eq!(
        live.fresh_or_next(None),
        Delivery::Snapshot(checkpoint(CHANGED, 1))
    );
    live.poll(&[1, 2, 3, 4, 5]);
    assert_eq!(
        live.fresh_or_next(old_cursor),
        Delivery::Snapshot(checkpoint(CHANGED, 3))
    );
}

#[test]
fn rejects_gaps_and_foreign_events_atomically_and_accepts_a_new_incarnation_snapshot() {
    let mut live = Live::new(64);
    let initial = live.configure(INITIAL);
    live.run(initial, &[1]);
    let mut replay = Replay::default();
    assert_eq!(live.apply(&mut replay), Applied::Changed(vec![]));
    live.poll(&[1, 2, 3, 4]);
    let batch = events(live.fresh_or_next(replay.cursor()));
    let first = batch[0].clone();
    for cursor in [
        batch[2].cursor,
        checkpoint(CHANGED, 2),
        checkpoint(REPLACED, 2),
        Cursor {
            incarnation: INCARNATION + 1,
            ..batch[1].cursor
        },
        checkpoint(scope(PEER, 3, 11), 2),
    ] {
        let invalid = Occurrence {
            cursor,
            ..batch[1].clone()
        };
        assert_eq!(
            replay.apply(
                peer(PEER),
                peer(PEER),
                Delivery::Events(vec![first.clone(), invalid])
            ),
            Applied::ResyncRequired
        );
        assert_eq!(replay.cursor(), Some(checkpoint(INITIAL, 0)));
    }
    assert_eq!(
        replay.apply(
            peer(PEER),
            peer(PEER),
            Delivery::Events(vec![first.clone(), first.clone()])
        ),
        Applied::Changed(vec![first])
    );
    assert_eq!(replay.cursor(), Some(checkpoint(INITIAL, 1)));
    let other_incarnation = Peer {
        incarnation: INCARNATION + 1,
        ..peer(PEER)
    };
    assert_eq!(
        replay.apply(
            other_incarnation,
            other_incarnation,
            Delivery::Events(batch)
        ),
        Applied::ResyncRequired
    );
    let restart = Cursor {
        incarnation: other_incarnation.incarnation,
        ..checkpoint(scope(PEER, 0, INITIAL.configuration), 0)
    };
    assert_eq!(
        replay.apply(
            other_incarnation,
            other_incarnation,
            Delivery::Snapshot(restart)
        ),
        Applied::Changed(vec![])
    );
    assert_eq!(replay.cursor(), Some(restart));
    assert_eq!(
        live.fresh_or_next(Some(restart)),
        Delivery::Snapshot(checkpoint(INITIAL, 3))
    );
}

#[test]
fn equivalent_reconnect_keeps_history_but_old_lease_replies_and_polls_cannot_apply() {
    let mut live = Live::new(64);
    let initial = live.configure(INITIAL);
    live.run(initial, &[1]);
    let mut replay = Replay::default();
    assert_eq!(live.apply(&mut replay), Applied::Changed(vec![]));
    live.poll(&[1, 2]);
    let old_response = live.fresh_or_next(replay.cursor());
    let operation = live.wake();
    let index = live.fixture.sends();
    let mut old_poll = live.start(operation);
    let response = live.response(index, &[1, 2, 3]);
    live.complete(&mut old_poll, &response).unwrap();

    live.replace_lease(LEASE_2);
    assert_eq!(live.feed.delivery(peer(PEER), replay.cursor()), None);
    assert_eq!(
        replay.apply(peer(LEASE_2), peer(PEER), old_response),
        Applied::StalePeer
    );
    assert_eq!(replay.cursor(), Some(checkpoint(INITIAL, 0)));
    assert_eq!(live.finish(&mut old_poll), Err(ReadError::Cancelled));
    let expected = events(live.fresh_or_next(replay.cursor()));
    assert_eq!(expected.len(), 1);
    assert_eq!(live.apply(&mut replay), Applied::Changed(expected));
    live.poll(&[1, 2, 3]);
    let expected = events(live.fresh_or_next(replay.cursor()));
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].event.pull_request_number, 3);
    assert_eq!(live.apply(&mut replay), Applied::Changed(expected));

    live.feed.detach(LEASE_2);
    live.feed.retire(LEASE_2.session);
    assert_eq!(live.feed.delivery(peer(LEASE_2), replay.cursor()), None);
    live.replace_lease(NEW_ACCOUNT);
    let replacement = live.configure(REPLACED);
    live.run(replacement, &[1, 3]);
    live.poll(&[1, 3, 4]);
    let foreign = events(live.fresh_or_next(Some(checkpoint(REPLACED, 0))));
    assert_eq!(
        replay.apply(
            peer(NEW_ACCOUNT),
            peer(NEW_ACCOUNT),
            Delivery::Events(foreign)
        ),
        Applied::ResyncRequired
    );
    assert_eq!(live.apply(&mut replay), Applied::Changed(vec![]));
    assert_eq!(replay.cursor(), Some(checkpoint(REPLACED, 1)));
    assert_eq!(live.apply(&mut replay), Applied::Kept);
}

#[test]
fn generation_retirement_blocks_continuations_and_canceled_results_do_not_advance_the_baseline() {
    let mut live = Live::new(64);
    let initial = live.configure(INITIAL);
    live.run(initial, &[1]);
    let operation = live.wake();
    let mut retired = live.start(operation);
    let completion = live
        .fixture
        .complete(1, 200, &listing(&row(2, ""), 2, Some(r#""more""#), ""))
        .pop()
        .unwrap();
    let changed = live.configure(CHANGED);
    assert_eq!(
        live.complete(&mut retired, &completion),
        Err(ReadError::Cancelled)
    );
    assert_eq!(live.finish(&mut retired), Err(ReadError::Cancelled));
    assert_eq!(live.fixture.sends(), 2);

    let mut canceled = live.start(changed);
    let completion = live.response(2, &[1, 2]);
    live.complete(&mut canceled, &completion).unwrap();
    assert_eq!(
        live.scheduler.cancel(changed),
        Some(Effect::Cancel(changed))
    );
    assert!(!live.finish(&mut canceled).unwrap());
    assert_eq!(
        live.fresh_or_next(None),
        Delivery::Snapshot(checkpoint(CHANGED, 0))
    );
    live.poll(&[1, 2]);
    let retained = events(live.fresh_or_next(Some(checkpoint(CHANGED, 0))));
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].event.pull_request_number, 2);
}

#[test]
fn rejected_tickets_and_a_mismatched_coordinator_account_send_no_requests() {
    let mut live = Live::new(64);
    let canceled = live.configure(INITIAL);
    assert_eq!(
        live.scheduler.cancel(canceled),
        Some(Effect::Cancel(canceled))
    );
    assert!(matches!(
        live.try_start(canceled),
        Err(ReadError::Cancelled)
    ));
    assert!(!live.scheduler.finish(canceled));

    let active = live.wake();
    live.fixture
        .reads
        .install_credentials(CredentialScope {
            lease: PEER.lease,
            ..NEW_ACCOUNT
        })
        .unwrap();
    assert!(matches!(live.try_start(active), Err(ReadError::Cancelled)));
    assert_eq!(live.fixture.sends(), 0);
    assert!(live.scheduler.finish(active));
    assert_eq!(
        live.fresh_or_next(None),
        Delivery::Snapshot(checkpoint(INITIAL, 0))
    );
}

#[test]
fn cancellation_and_interval_replacement_block_held_pages_without_clearing_replacement_work() {
    for retime in [false, true] {
        let mut live = Live::new(64);
        let initial = live.configure(INITIAL);
        live.run(initial, &[1]);
        let old = live.wake();
        let mut poll = live.start(old);
        let held = live
            .fixture
            .complete(1, 200, &listing(&row(2, ""), 2, Some(r#""more""#), ""))
            .pop()
            .unwrap();

        let replacement = if retime {
            let effects = live.scheduler.configure(
                PEER,
                Configuration {
                    interval_seconds: 45,
                    ..configuration(INITIAL, 99)
                },
                live.fixture.time.get(),
            );
            let [
                Effect::Start(dashboard),
                Effect::Cancel(canceled),
                Effect::Start(replacement),
            ] = effects.as_slice()
            else {
                panic!("expected notification replacement and retimed dashboard, got {effects:?}");
            };
            assert_eq!(*canceled, old);
            assert_eq!(dashboard.timeline(), Timeline::Dashboard);
            assert_eq!(replacement.timeline(), Timeline::Notifications);
            assert!(live.scheduler.finish(*dashboard));
            Some(*replacement)
        } else {
            assert_eq!(live.scheduler.cancel(old), Some(Effect::Cancel(old)));
            None
        };
        assert!(matches!(live.try_start(old), Err(ReadError::Cancelled)));
        assert_eq!(live.complete(&mut poll, &held), Err(ReadError::Cancelled));
        assert!(!live.finish(&mut poll).unwrap());
        assert_eq!(live.fixture.sends(), 2);
        assert_eq!(
            live.fresh_or_next(None),
            Delivery::Snapshot(checkpoint(INITIAL, 0))
        );

        let replacement = replacement.unwrap_or_else(|| live.wake());
        live.run(replacement, &[1, 2]);
        let published = events(live.fresh_or_next(Some(checkpoint(INITIAL, 0))));
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].event.pull_request_number, 2);
    }
}
