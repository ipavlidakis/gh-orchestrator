use super::cache::{Cache, Entry, Key};
use super::throttle::Throttles;
use super::{
    AttemptId, Clock, Completion, CredentialScope, Partition, ReadError, ReadKind, ReadPolicy,
    ReadRequest, ReadScope, Response, SessionIdentity, Subscription, Transport, TransportFailure,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

enum FlightState {
    Sending(AttemptId),
    Waiting(Duration),
}

struct Flight {
    key: Key,
    scope: ReadScope,
    previous: Option<Entry>,
    subscribers: BTreeSet<u64>,
    state: FlightState,
}

impl Flight {
    fn completion(
        &self,
        subscription: Subscription,
        result: Result<Arc<[u8]>, ReadError>,
    ) -> Completion {
        Completion {
            subscription,
            scope: self.scope,
            result,
        }
    }

    fn complete(self, id: u64, result: Result<Arc<[u8]>, ReadError>) -> Vec<Completion> {
        self.subscribers
            .iter()
            .map(|&subscriber| {
                self.completion(
                    Subscription { flight: id, id: subscriber },
                    result.clone(),
                )
            })
            .collect()
    }
}

/// Serial owner of read policy for one backend instance.
///
/// The driver serializes scope changes, subscriptions, timer wakes, and
/// transport completions. It owns scheduling, delivery, and the lifetime of
/// the injected clock and transport.
pub struct ReadCoordinator<C, T> {
    clock: C,
    transport: T,
    policy: ReadPolicy,
    cache: Cache,
    throttles: Throttles,
    credentials: Option<CredentialScope>,
    authenticated_generation: u64,
    anonymous_generation: u64,
    next_id: u64,
    flights: HashMap<u64, Flight>,
    flight_ids: HashMap<Key, u64>,
}

impl<C: Clock, T: Transport> ReadCoordinator<C, T> {
    /// Creates a coordinator with vacant authenticated and anonymous partitions.
    pub fn new(clock: C, transport: T, policy: ReadPolicy) -> Self {
        Self {
            clock,
            transport,
            policy,
            cache: Cache::new(policy),
            throttles: Throttles::default(),
            credentials: None,
            authenticated_generation: 0,
            anonymous_generation: 0,
            next_id: 0,
            flights: HashMap::new(),
            flight_ids: HashMap::new(),
        }
    }

    /// Returns the active scope. The authenticated scope is absent when signed out.
    pub fn scope(&self, partition: Partition) -> Option<ReadScope> {
        let (generation, lease) = match partition {
            Partition::Authenticated => {
                (self.authenticated_generation, Some(self.credentials?.lease))
            }
            Partition::Anonymous => (self.anonymous_generation, None),
        };
        Some(ReadScope {
            partition,
            generation,
            lease,
        })
    }

    /// Checks a pinned scope before an asynchronous driver publishes a result.
    pub fn is_current(&self, scope: ReadScope) -> bool {
        self.scope(scope.partition) == Some(scope)
    }

    /// Installs the active credential after provisioning succeeds. Reconnects
    /// with the same cache identity reuse cached bodies and throttle state.
    /// Returns cancellation completions for work retired by the change.
    pub fn set_credentials(&mut self, credentials: Option<CredentialScope>) -> Vec<Completion> {
        let previous = self.credentials;
        if previous == credentials {
            return Vec::new();
        }
        self.credentials = credentials;
        if previous.map(|value| value.session) == credentials.map(|value| value.session) {
            return self.cancel_matching(|key| key.partition == Partition::Authenticated);
        }
        self.throttles.retire_credentials();
        self.invalidate_partition(Partition::Authenticated)
    }

    /// Signs out only if the expected session still owns the credentials.
    pub fn retire_credentials(&mut self, expected: SessionIdentity) -> Vec<Completion> {
        if self
            .credentials
            .is_some_and(|credentials| credentials.session == expected)
        {
            return self.set_credentials(None);
        }
        Vec::new()
    }

    /// Advances a partition's generation, discarding validators and in-flight work.
    /// Active server throttle deadlines survive a refresh.
    pub fn invalidate_partition(&mut self, partition: Partition) -> Vec<Completion> {
        match partition {
            Partition::Authenticated => self.authenticated_generation += 1,
            Partition::Anonymous => self.anonymous_generation += 1,
        }
        self.cache.invalidate(|key| key.partition == partition);
        self.cancel_matching(|key| key.partition == partition)
    }

    /// Invalidates matching authenticated work only if the caller's scope is current.
    pub fn invalidate_authenticated(
        &mut self,
        scope: ReadScope,
        matches: impl Fn(&ReadRequest) -> bool,
    ) -> Vec<Completion> {
        if scope.partition != Partition::Authenticated || !self.is_current(scope) {
            return Vec::new();
        }
        let matches_key = |key: &Key| key.partition == scope.partition && matches(&key.request);
        self.cache.invalidate(matches_key);
        self.cancel_matching(matches_key)
    }

    /// Attaches a subscriber or starts its first wire attempt.
    /// A retired scope or active throttle can reject a new read before any send.
    pub fn subscribe(
        &mut self,
        scope: ReadScope,
        request: ReadRequest,
    ) -> Result<Subscription, ReadError> {
        if !self.is_current(scope) {
            return Err(ReadError::Cancelled);
        }

        let key = Key {
            partition: scope.partition,
            request: Arc::new(request),
        };
        let id = self.issue_id();
        if let Some(&flight) = self.flight_ids.get(&key) {
            self.flights
                .get_mut(&flight)
                .unwrap()
                .subscribers
                .insert(id);
            return Ok(Subscription { flight, id });
        }

        let now = self.clock.now();
        if let Some(limit) = self.throttles.active(&key, now) {
            return Err(ReadError::RateLimited(limit.clone()));
        }
        let previous = if key.request.kind == ReadKind::Rest {
            self.cache.get(&key, now)
        } else {
            None
        };
        let attempt = AttemptId {
            flight: id,
            retry: false,
        };
        self.flight_ids.insert(key.clone(), id);
        self.flights.insert(
            id,
            Flight {
                key,
                scope,
                previous,
                subscribers: BTreeSet::from([id]),
                state: FlightState::Sending(attempt),
            },
        );
        self.send(attempt);
        Ok(Subscription { flight: id, id })
    }

    /// Cancels one subscriber. Cancel transport work only when the last subscriber leaves.
    pub fn cancel(&mut self, subscription: Subscription) -> Option<Completion> {
        let flight = self.flights.get_mut(&subscription.flight)?;
        if !flight.subscribers.remove(&subscription.id) {
            return None;
        }
        let completion = flight.completion(subscription, Err(ReadError::Cancelled));
        if flight.subscribers.is_empty() {
            self.cancel_flight(subscription.flight);
        }
        Some(completion)
    }

    /// Resolves one wire attempt. Retired, superseded, or duplicate completions
    /// produce no subscriber outcomes and cannot modify cached representations.
    pub fn complete(
        &mut self,
        attempt: AttemptId,
        response: Result<Response, TransportFailure>,
    ) -> Vec<Completion> {
        let Some(flight) = self.flights.get_mut(&attempt.flight) else {
            return Vec::new();
        };
        if !matches!(flight.state, FlightState::Sending(current) if current == attempt) {
            return Vec::new();
        }

        let result = match response {
            Err(error) => Err(ReadError::Transport(error)),
            Ok(response) => {
                if matches!(response.status, 401 | 403 | 404 | 410) {
                    self.cache.remove(&flight.key);
                }
                let now = self.clock.now();
                if let Some(limit) = response.rate_limit {
                    self.throttles.record(&flight.key, &limit);
                    let retry_at = self
                        .throttles
                        .active(&flight.key, now)
                        .map_or(now, |active| active.retry_at);
                    let can_retry = self
                        .policy
                        .maximum_retry_delay
                        .is_some_and(|maximum| retry_at.saturating_sub(now) <= maximum);
                    if !attempt.retry && can_retry {
                        if retry_at == now {
                            let retry = AttemptId { retry: true, ..attempt };
                            flight.state = FlightState::Sending(retry);
                            self.send(retry);
                        } else {
                            flight.state = FlightState::Waiting(retry_at);
                        }
                        return Vec::new();
                    }
                    Err(ReadError::RateLimited(limit))
                } else {
                    resolve(&mut self.cache, flight, response, now)
                }
            }
        };
        self.remove_flight(attempt.flight)
            .complete(attempt.flight, result)
    }

    /// Returns the earliest retry wake, if one is pending.
    pub fn next_retry_at(&self) -> Option<Duration> {
        self.flights
            .values()
            .filter_map(|flight| match flight.state {
                FlightState::Waiting(deadline) => Some(deadline),
                FlightState::Sending(_) => None,
            })
            .min()
    }

    /// Processes retries due on the injected clock. The driver calls this after
    /// a timer fires. A newly extended throttle can reject the retry.
    pub fn wake_retries(&mut self) -> Vec<Completion> {
        let now = self.clock.now();
        let mut due: Vec<_> = self
            .flights
            .iter()
            .filter_map(|(&id, flight)| {
                matches!(flight.state, FlightState::Waiting(deadline) if deadline <= now)
                    .then_some(id)
            })
            .collect();
        due.sort_unstable();
        let mut completions = Vec::new();
        for id in due {
            let flight = self.flights.get_mut(&id).unwrap();
            if let Some(limit) = self.throttles.active(&flight.key, now).cloned() {
                completions.extend(
                    self.remove_flight(id)
                        .complete(id, Err(ReadError::RateLimited(limit))),
                );
            } else {
                let attempt = AttemptId { flight: id, retry: true };
                flight.state = FlightState::Sending(attempt);
                self.send(attempt);
            }
        }
        completions
    }

    fn issue_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn send(&mut self, attempt: AttemptId) {
        let flight = &self.flights[&attempt.flight];
        self.transport.send(
            attempt,
            flight.scope,
            &flight.key.request,
            flight.previous.as_ref().map(|cached| &cached.validator),
        );
    }

    fn remove_flight(&mut self, id: u64) -> Flight {
        let flight = self.flights.remove(&id).unwrap();
        self.flight_ids.remove(&flight.key);
        flight
    }

    fn cancel_flight(&mut self, id: u64) -> Vec<Completion> {
        let flight = self.remove_flight(id);
        if let FlightState::Sending(attempt) = flight.state {
            self.transport.cancel(attempt);
        }
        flight.complete(id, Err(ReadError::Cancelled))
    }

    fn cancel_matching(&mut self, matches: impl Fn(&Key) -> bool) -> Vec<Completion> {
        let mut flights: Vec<_> = self
            .flights
            .iter()
            .filter_map(|(&id, flight)| matches(&flight.key).then_some(id))
            .collect();
        flights.sort_unstable();
        flights
            .into_iter()
            .flat_map(|id| self.cancel_flight(id))
            .collect()
    }
}

fn resolve(
    cache: &mut Cache,
    flight: &Flight,
    response: Response,
    now: Duration,
) -> Result<Arc<[u8]>, ReadError> {
    let is_rest = flight.key.request.kind == ReadKind::Rest;
    if is_rest && response.status == 304 {
        let previous = flight
            .previous
            .as_ref()
            .ok_or(ReadError::UnmatchedNotModified)?;
        let body = Arc::clone(&previous.body);
        cache.store(
            &flight.key,
            Arc::clone(&body),
            response.cache,
            Some(previous),
            now,
        );
        return Ok(body);
    }
    if !(200..300).contains(&response.status) {
        return Err(ReadError::HttpStatus(response.status));
    }
    let body = Arc::from(response.body);
    if is_rest && response.status == 200 {
        cache.store(&flight.key, Arc::clone(&body), response.cache, None, now);
    }
    Ok(body)
}
