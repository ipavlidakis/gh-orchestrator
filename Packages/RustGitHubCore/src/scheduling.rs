//! Polling cadence and operation fencing for the authenticated backend.

use crate::reads::{CredentialScope, SessionIdentity};
use std::time::Duration;

/// An independently scheduled authenticated workload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Timeline {
    Dashboard,
    Notifications,
}

/// Scheduling inputs derived from the runtime's effective settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Configuration {
    /// Changes when the category, repositories, page size or dashboard scope changes.
    pub dashboard_scope: u128,
    /// Changes when the effective notification scope changes. Empty subscriptions use `None`.
    pub notification_scope: Option<u128>,
    /// The shared interval in seconds, clamped to the supported settings range.
    pub interval_seconds: i64,
}

/// A planned operation and its scope. Return this ticket on terminal completion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Operation {
    sequence: u64,
    timeline: Timeline,
    scope: u128,
    credential: CredentialScope,
}

impl Operation {
    pub fn timeline(self) -> Timeline {
        self.timeline
    }

    pub fn scope(self) -> u128 {
        self.scope
    }

    pub fn credential(self) -> CredentialScope {
        self.credential
    }
}

/// Work for the caller's authenticated driver, in the order returned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    /// Submit the operation through the shared read coordinator, which decides HTTP eligibility.
    Start(Operation),
    /// Cancel the submitted operation and report its terminal completion, even if it sent no HTTP.
    Cancel(Operation),
}

/// Serial scheduling state for one runtime incarnation.
///
/// Supply elapsed time from one monotonic clock that advances during system sleep.
/// Drive each deadline independently, including while a session is detached.
/// The caller owns timers, the authenticated coordinator and snapshot publication.
#[derive(Default)]
pub struct Scheduler {
    session: Option<SessionIdentity>,
    installation: Option<CredentialScope>,
    dashboard: TimelineState,
    notifications: TimelineState,
    last_operation: u64,
}

impl Scheduler {
    /// Applies a host-admitted installation after the read coordinator accepts it.
    /// An equivalent session keeps settings and cadence across fresh leases.
    pub fn install(&mut self, credential: CredentialScope) -> Vec<Effect> {
        if self.installation == Some(credential) {
            return Vec::new();
        }
        let effects = if self.session == Some(credential.session) {
            self.cancel_all()
        } else {
            self.reset()
        };
        self.session = Some(credential.session);
        self.installation = Some(credential);
        effects
    }

    /// Cancels work for the matching peer while retaining the two deadlines.
    pub fn detach(&mut self, credential: CredentialScope) -> Vec<Effect> {
        if self.installation != Some(credential) {
            return Vec::new();
        }
        self.installation = None;
        self.cancel_all()
    }

    /// Clears both schedules when the matching account is retired, including while detached.
    pub fn retire(&mut self, session: SessionIdentity) -> Vec<Effect> {
        if self.session != Some(session) {
            return Vec::new();
        }
        self.installation = None;
        self.session = None;
        self.reset()
    }

    /// Applies effective settings for the current peer and ticks each restarted timeline once.
    /// Retiming the dashboard keeps its active listing. Retiming notifications retires their poll.
    pub fn configure(
        &mut self,
        credential: CredentialScope,
        configuration: Configuration,
        now: Duration,
    ) -> Vec<Effect> {
        if self.installation != Some(credential) {
            return Vec::new();
        }
        let interval = Duration::from_secs(configuration.interval_seconds.clamp(15, 900) as u64);
        let mut effects = Vec::new();
        self.retime(
            Timeline::Dashboard,
            Some(configuration.dashboard_scope),
            interval,
            now,
            &mut effects,
        );
        self.retime(
            Timeline::Notifications,
            configuration.notification_scope,
            interval,
            now,
            &mut effects,
        );
        effects
    }

    /// Returns the next cadence wake for this timeline on the supplied clock.
    pub fn deadline(&self, timeline: Timeline) -> Option<Duration> {
        self.state(timeline)
            .cadence
            .and_then(|cadence| cadence.deadline)
    }

    /// Handles a timer or system wake for this timeline. A due wake consumes one tick and
    /// schedules the next from `now`, even if the operation is busy or the peer is detached.
    pub fn wake(&mut self, timeline: Timeline, now: Duration) -> Option<Effect> {
        let cadence = self.state_mut(timeline).cadence.as_mut()?;
        if now < cadence.deadline? {
            return None;
        }
        cadence.deadline = now.checked_add(cadence.interval);
        self.start(timeline)
    }

    /// Starts an ordinary dashboard refresh if the matching peer and scope are idle.
    /// An overlapping refresh coalesces with the current listing and leaves its deadline intact.
    pub fn refresh_dashboard(
        &mut self,
        credential: CredentialScope,
        scope: u128,
    ) -> Option<Effect> {
        if self.installation != Some(credential)
            || self.dashboard.cadence.map(|cadence| cadence.scope) != Some(scope)
        {
            return None;
        }
        self.start(Timeline::Dashboard)
    }

    /// Cancels a matching operation. Its slot stays occupied until terminal completion
    /// unless its scope or account retires first.
    pub fn cancel(&mut self, operation: Operation) -> Option<Effect> {
        let state = self.state_mut(operation.timeline);
        if state.flight?.operation != operation {
            return None;
        }
        state.cancel()
    }

    /// Checks whether a ticket may start or continue work without consuming its slot.
    pub fn is_active(&self, operation: Operation) -> bool {
        self.state(operation.timeline)
            .flight
            .is_some_and(|flight| flight.operation == operation && !flight.cancelled)
    }

    /// Checks slot ownership until terminal completion, including canceled work still draining.
    pub fn is_pending(&self, operation: Operation) -> bool {
        self.state(operation.timeline)
            .flight
            .is_some_and(|flight| flight.operation == operation)
    }

    /// Clears a matching terminal operation and returns whether its result may be published.
    /// A duplicate, canceled or superseded completion cannot affect a replacement.
    pub fn finish(&mut self, operation: Operation) -> bool {
        let state = self.state_mut(operation.timeline);
        let Some(flight) = state.flight else {
            return false;
        };
        if flight.operation != operation {
            return false;
        }
        state.flight = None;
        !flight.cancelled
    }

    fn retime(
        &mut self,
        timeline: Timeline,
        scope: Option<u128>,
        interval: Duration,
        now: Duration,
        effects: &mut Vec<Effect>,
    ) {
        let state = self.state_mut(timeline);
        let same_scope = state.cadence.map(|cadence| cadence.scope) == scope;
        if same_scope
            && state
                .cadence
                .is_none_or(|cadence| cadence.interval == interval)
        {
            return;
        }
        if !same_scope || timeline == Timeline::Notifications {
            effects.extend(state.cancel());
            state.flight = None;
        }
        state.cadence = scope.map(|scope| Cadence {
            scope,
            interval,
            deadline: now.checked_add(interval),
        });
        effects.extend(self.start(timeline));
    }

    fn start(&mut self, timeline: Timeline) -> Option<Effect> {
        let credential = self.installation?;
        let state = self.state(timeline);
        let scope = state.cadence?.scope;
        if state.flight.is_some() {
            return None;
        }
        self.last_operation = self.last_operation.checked_add(1)?;
        let operation = Operation {
            sequence: self.last_operation,
            timeline,
            scope,
            credential,
        };
        self.state_mut(timeline).flight = Some(Flight {
            operation,
            cancelled: false,
        });
        Some(Effect::Start(operation))
    }

    fn cancel_all(&mut self) -> Vec<Effect> {
        [self.dashboard.cancel(), self.notifications.cancel()]
            .into_iter()
            .flatten()
            .collect()
    }

    fn reset(&mut self) -> Vec<Effect> {
        let effects = self.cancel_all();
        self.dashboard = TimelineState::default();
        self.notifications = TimelineState::default();
        effects
    }

    fn state(&self, timeline: Timeline) -> &TimelineState {
        match timeline {
            Timeline::Dashboard => &self.dashboard,
            Timeline::Notifications => &self.notifications,
        }
    }

    fn state_mut(&mut self, timeline: Timeline) -> &mut TimelineState {
        match timeline {
            Timeline::Dashboard => &mut self.dashboard,
            Timeline::Notifications => &mut self.notifications,
        }
    }
}

#[derive(Clone, Copy)]
struct Cadence {
    scope: u128,
    interval: Duration,
    deadline: Option<Duration>,
}

#[derive(Clone, Copy)]
struct Flight {
    operation: Operation,
    cancelled: bool,
}

#[derive(Default)]
struct TimelineState {
    cadence: Option<Cadence>,
    flight: Option<Flight>,
}

impl TimelineState {
    fn cancel(&mut self) -> Option<Effect> {
        let flight = self.flight.as_mut()?;
        if flight.cancelled {
            return None;
        }
        flight.cancelled = true;
        Some(Effect::Cancel(flight.operation))
    }
}
