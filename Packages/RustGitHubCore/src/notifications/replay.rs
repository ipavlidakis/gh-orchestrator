//! Notification occurrence history and atomic replay for one independently versioned scope.

use super::reader::{Endpoints, Poll, RepositoryRequest, ResponseFields};
use super::{Baseline, Event, Generation, Scope, Subscriptions};
use crate::reads::{
    Clock, Completion, CredentialScope, Partition, ReadCoordinator, ReadError, ReadScope,
    SessionIdentity, Transport,
};
use crate::scheduling::{Operation, Scheduler, Timeline};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

const HISTORY_LIMIT: usize = 64;
const BATCH_LIMIT: usize = 3;

/// The logical notification generation and its effective scheduling scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScopeGeneration {
    pub generation: Generation,
    pub configuration: u128,
}

/// The notification-only checkpoint. A physical lease change can keep this cursor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cursor {
    pub incarnation: u128,
    pub scope: ScopeGeneration,
    pub revision: u64,
}

/// The verified service incarnation and credential lease for a request or response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Peer {
    pub incarnation: u128,
    pub credential: CredentialScope,
}

/// A distinct occurrence at a revision. The same semantic event may occur again.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Occurrence {
    pub cursor: Cursor,
    pub event: Arc<Event>,
}

/// A quiet notification snapshot or an ordered batch of live occurrences.
#[derive(Debug, Eq, PartialEq)]
pub enum Delivery {
    Snapshot(Cursor),
    Events(Vec<Occurrence>),
}

/// Server-side notification baseline and replay state for one service incarnation.
pub struct Feed {
    incarnation: u128,
    installation: Option<CredentialScope>,
    cursor: Option<Cursor>,
    history_limit: usize,
    history: VecDeque<Occurrence>,
    baseline: Baseline,
}

impl Feed {
    /// Creates a quiet feed. Retain between 1 and 64 recent occurrences.
    pub fn new(incarnation: u128, history_limit: usize) -> Self {
        Self {
            incarnation,
            installation: None,
            cursor: None,
            history_limit: history_limit.clamp(1, HISTORY_LIMIT),
            history: VecDeque::new(),
            baseline: Baseline::default(),
        }
    }

    /// Records a host-admitted installation. An equivalent credential keeps the replay state.
    pub fn install(&mut self, credential: CredentialScope) {
        if let Some(cursor) = self.cursor {
            let previous = cursor.scope.generation.account;
            if previous != credential.session {
                self.retire(previous);
            }
        }
        self.installation = Some(credential);
    }

    /// Removes the matching physical lease while retaining its account's baseline and history.
    pub fn detach(&mut self, credential: CredentialScope) {
        if self.installation == Some(credential) {
            self.installation = None;
        }
    }

    /// Clears a retired account, including when its last peer has already detached.
    pub fn retire(&mut self, account: SessionIdentity) {
        if self
            .installation
            .is_some_and(|peer| peer.session == account)
        {
            self.installation = None;
        }
        if self
            .cursor
            .is_some_and(|cursor| cursor.scope.generation.account == account)
        {
            self.baseline.retire(account);
            self.cursor = None;
            self.history.clear();
        }
    }

    /// Applies a newer notification generation for the current peer. Every accepted change
    /// restarts replay at revision zero. The baseline keeps still-comparable settings.
    pub fn configure(
        &mut self,
        credential: CredentialScope,
        scope: ScopeGeneration,
        subscriptions: Subscriptions,
        retired: &BTreeSet<Scope>,
    ) -> bool {
        if self.installation != Some(credential)
            || credential.session != scope.generation.account
            || !self
                .baseline
                .configure(scope.generation, subscriptions, retired)
        {
            return false;
        }
        self.cursor = Some(Cursor {
            incarnation: self.incarnation,
            scope,
            revision: 0,
        });
        self.history.clear();
        true
    }

    /// Computes a delivery for an admitted request on the current verified peer.
    /// A fresh or gapped subscriber receives a quiet snapshot at the latest revision.
    pub fn delivery(&self, peer: Peer, after: Option<Cursor>) -> Option<Delivery> {
        if peer.incarnation != self.incarnation || self.installation != Some(peer.credential) {
            return None;
        }
        let current = self.cursor?;
        let Some(after) = after.filter(|after| {
            after.incarnation == current.incarnation
                && after.scope.generation.account == current.scope.generation.account
        }) else {
            return Some(Delivery::Snapshot(current));
        };
        if after.scope.generation.epoch < current.scope.generation.epoch
            && self
                .history
                .front()
                .is_some_and(|item| item.cursor.revision == 1)
        {
            // A continuing same-account subscriber can replay the change from its first event.
            return Some(Delivery::Snapshot(Cursor {
                revision: 0,
                ..current
            }));
        }
        if after.scope != current.scope || after.revision > current.revision {
            return Some(Delivery::Snapshot(current));
        }
        if after.revision == current.revision {
            return Some(Delivery::Events(Vec::new()));
        }
        let mut updates = self
            .history
            .iter()
            .skip_while(|item| item.cursor.revision <= after.revision);
        let Some(first) = updates.next() else {
            return Some(Delivery::Snapshot(current));
        };
        if first.cursor.revision != after.revision + 1 {
            return Some(Delivery::Snapshot(current));
        }
        Some(Delivery::Events(
            std::iter::once(first)
                .chain(updates)
                .take(BATCH_LIMIT)
                .cloned()
                .collect(),
        ))
    }

    /// Starts the notification reader for an active scheduler ticket. The configured generation
    /// and the coordinator's current authenticated account and lease must match the ticket.
    /// Report a failed start to the scheduler as a terminal operation.
    pub fn start_poll(
        &self,
        operation: Operation,
        scheduler: &Scheduler,
        scope: ScopeGeneration,
        endpoints: Endpoints,
        requests: impl IntoIterator<Item = RepositoryRequest>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<ScheduledPoll, ReadError> {
        if operation.timeline() != Timeline::Notifications
            || operation.scope() != scope.configuration
            || !scheduler.is_active(operation)
            || !self.is_current(operation.credential(), scope)
            || reads.retained_authenticated_identity() != Some(operation.credential().session)
        {
            return Err(ReadError::Cancelled);
        }
        let read_scope = reads
            .scope(Partition::Authenticated)
            .filter(|read_scope| read_scope.lease() == Some(operation.credential().lease))
            .ok_or(ReadError::Cancelled)?;
        let poll = Poll::start(endpoints, Some(read_scope), requests, reads)?;
        Ok(ScheduledPoll {
            operation,
            scope,
            read_scope,
            poll,
        })
    }

    fn is_current(&self, credential: CredentialScope, scope: ScopeGeneration) -> bool {
        self.installation == Some(credential)
            && self.cursor.is_some_and(|cursor| cursor.scope == scope)
    }

    fn append(&mut self, events: Vec<Event>) {
        let mut cursor = self.cursor.expect("a current poll has a configured cursor");
        for event in events {
            let Some(revision) = cursor.revision.checked_add(1) else {
                break;
            };
            cursor.revision = revision;
            if self.history.len() == self.history_limit {
                self.history.pop_front();
            }
            self.history.push_back(Occurrence {
                cursor,
                event: Arc::new(event),
            });
        }
        self.cursor = Some(cursor);
    }
}

/// A notification read tied to the scheduler ticket and generation that began it.
pub struct ScheduledPoll {
    operation: Operation,
    scope: ScopeGeneration,
    read_scope: ReadScope,
    poll: Poll,
}

impl ScheduledPoll {
    /// Routes a completion on the current lease and generation. An error terminates the poll.
    pub fn complete(
        &mut self,
        feed: &Feed,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        completion: &Completion,
        fields: &impl ResponseFields,
    ) -> Result<(), ReadError> {
        let result = if scheduler.is_active(self.operation) && self.is_current(feed, reads) {
            self.poll.complete(reads, completion, fields)
        } else {
            Err(ReadError::Cancelled)
        };
        if result.is_err() {
            self.cancel(scheduler, reads);
        }
        result
    }

    /// Applies a complete poll once. Call after processing coordinator completions.
    /// Returns true if the current baseline accepted the result, including a quiet result.
    pub fn finish(
        &mut self,
        feed: &mut Feed,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<bool, ReadError> {
        if !self.is_current(feed, reads) {
            self.cancel(scheduler, reads);
            return Err(ReadError::Cancelled);
        }
        let results = match self.poll.take_results(reads) {
            Ok(Some(results)) => results,
            Ok(None) => return Ok(false),
            Err(error) => {
                scheduler.finish(self.operation);
                return Err(error);
            }
        };
        if !scheduler.finish(self.operation) {
            return Ok(false);
        }
        let snapshots: Vec<_> = results.into_iter().map(|result| result.snapshot).collect();
        let Some(events) = feed.baseline.evaluate(self.scope.generation, &snapshots) else {
            return Ok(false);
        };
        feed.append(events);
        Ok(true)
    }

    /// Stops this poll and releases its scheduler ticket. Drive coordinator effects normally.
    pub fn cancel(
        &mut self,
        scheduler: &mut Scheduler,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) {
        self.poll.cancel(reads);
        scheduler.finish(self.operation);
    }

    fn is_current(&self, feed: &Feed, reads: &ReadCoordinator<impl Clock, impl Transport>) -> bool {
        feed.is_current(self.operation.credential(), self.scope)
            && reads.is_current(self.read_scope)
    }
}

/// The outcome of applying a notification snapshot or occurrence batch.
#[derive(Debug, Eq, PartialEq)]
pub enum Applied {
    Kept,
    Changed(Vec<Occurrence>),
    ResyncRequired,
    StalePeer,
}

/// Consumer replay state. Keep a checkpoint across an equivalent physical reconnect.
#[derive(Default)]
pub struct Replay {
    cursor: Option<Cursor>,
}

impl Replay {
    pub fn cursor(&self) -> Option<Cursor> {
        self.cursor
    }

    /// Applies the response atomically. Supply the currently verified peer and the peer on
    /// which the response was requested. On resync, request a fresh delivery without a cursor.
    pub fn apply(&mut self, current: Peer, from: Peer, delivery: Delivery) -> Applied {
        if current != from {
            return Applied::StalePeer;
        }
        match delivery {
            Delivery::Snapshot(cursor) => self.apply_snapshot(current, cursor),
            Delivery::Events(events) => self.apply_events(current, events),
        }
    }

    fn apply_snapshot(&mut self, peer: Peer, cursor: Cursor) -> Applied {
        if !matches_peer(cursor, peer) {
            return Applied::ResyncRequired;
        }
        if let Some(previous) = self
            .cursor
            .filter(|previous| previous.incarnation == cursor.incarnation)
        {
            if cursor.scope.generation.epoch < previous.scope.generation.epoch {
                return Applied::Kept;
            }
            if cursor.scope.generation.epoch == previous.scope.generation.epoch {
                if cursor.scope != previous.scope {
                    return Applied::ResyncRequired;
                }
                if cursor.revision <= previous.revision {
                    return Applied::Kept;
                }
            }
        }
        self.cursor = Some(cursor);
        Applied::Changed(Vec::new())
    }

    fn apply_events(&mut self, peer: Peer, events: Vec<Occurrence>) -> Applied {
        let Some(initial) = self.cursor.filter(|cursor| matches_peer(*cursor, peer)) else {
            return Applied::ResyncRequired;
        };
        let mut last = initial;
        let mut accepted = Vec::new();
        for item in events {
            let next = item.cursor;
            if !matches_peer(next, peer) {
                return Applied::ResyncRequired;
            }
            if next.scope.generation.epoch < last.scope.generation.epoch {
                continue;
            }
            if next.scope != last.scope {
                return Applied::ResyncRequired;
            }
            if next.revision <= last.revision {
                continue;
            }
            if next.revision - last.revision != 1 {
                return Applied::ResyncRequired;
            }
            last = next;
            accepted.push(item);
        }
        if last == initial {
            return Applied::Kept;
        }
        self.cursor = Some(last);
        Applied::Changed(accepted)
    }
}

fn matches_peer(cursor: Cursor, peer: Peer) -> bool {
    cursor.incarnation == peer.incarnation
        && cursor.scope.generation.account == peer.credential.session
}
