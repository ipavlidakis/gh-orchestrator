use gh_rust_github_core::reads::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

struct FakeClock(Rc<Cell<Duration>>);

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

#[derive(Clone)]
struct Send {
    attempt: AttemptId,
    scope: ReadScope,
    request: ReadRequest,
    validator: Option<Validator>,
}

#[derive(Default)]
struct Traffic {
    sends: Vec<Send>,
    cancels: Vec<AttemptId>,
}

struct FakeTransport(Rc<RefCell<Traffic>>);

impl Transport for FakeTransport {
    fn send(
        &mut self,
        attempt: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        self.0.borrow_mut().sends.push(Send {
            attempt,
            scope,
            request: request.clone(),
            validator: validator.cloned(),
        });
    }

    fn cancel(&mut self, attempt: AttemptId) {
        self.0.borrow_mut().cancels.push(attempt);
    }
}

struct Harness {
    core: ReadCoordinator<FakeClock, FakeTransport>,
    time: Rc<Cell<Duration>>,
    traffic: Rc<RefCell<Traffic>>,
}

impl Harness {
    fn new(policy: ReadPolicy) -> Self {
        let time = Rc::new(Cell::new(Duration::ZERO));
        let traffic = Rc::new(RefCell::new(Traffic::default()));
        let mut core = ReadCoordinator::new(
            FakeClock(Rc::clone(&time)),
            FakeTransport(Rc::clone(&traffic)),
            policy,
        );
        assert!(
            core.install_credentials(credentials(1, 1))
                .unwrap()
                .is_empty()
        );
        Self {
            core,
            time,
            traffic,
        }
    }

    fn scope(&self, partition: Partition) -> ReadScope {
        self.core.scope(partition).unwrap()
    }

    fn subscribe(&mut self, partition: Partition, request: ReadRequest) -> Subscription {
        self.core.subscribe(self.scope(partition), request).unwrap()
    }

    fn auth(&mut self, request: ReadRequest) -> Subscription {
        self.subscribe(Partition::Authenticated, request)
    }

    fn now(&self, seconds: u64) {
        self.time.set(Duration::from_secs(seconds));
    }

    fn sends(&self) -> usize {
        self.traffic.borrow().sends.len()
    }

    fn sent(&self, index: usize) -> Send {
        self.traffic.borrow().sends[index].clone()
    }

    fn reply(&mut self, index: usize, response: Response) -> Vec<Completion> {
        self.core.complete(self.sent(index).attempt, Ok(response))
    }

    fn seed(&mut self, path: &str, body: &[u8], tag: &str) {
        let index = self.sends();
        let subscriber = self.auth(rest(path));
        expect_one(&self.reply(index, tagged(body, tag)), subscriber, Ok(body));
    }
}

fn credentials(session: u128, lease: u128) -> CredentialScope {
    CredentialScope {
        session: SessionIdentity(session),
        lease: LeaseId(lease),
    }
}

fn request(path: &str, kind: ReadKind, body: Option<Vec<u8>>) -> ReadRequest {
    ReadRequest::new(
        Origin::new("https", "api.github.test", None),
        path,
        "fixture",
        kind,
        body,
    )
}

fn rest(path: &str) -> ReadRequest {
    request(path, ReadKind::Rest, None)
}

fn graphql() -> ReadRequest {
    request(
        "/graphql",
        ReadKind::GraphQl,
        Some(b"{viewer{login}}".to_vec()),
    )
}

fn response(status: u16, body: &[u8]) -> Response {
    Response {
        status,
        body: body.to_vec(),
        cache: CacheHeaders::default(),
        rate_limit: None,
    }
}

fn tagged(body: &[u8], etag: &str) -> Response {
    let mut reply = response(200, body);
    reply.cache.etag = Some(etag.to_owned());
    reply
}

fn throttled(status: u16, kind: LimitKind, until_seconds: u64) -> Response {
    let mut reply = response(status, b"");
    reply.rate_limit = Some(RateLimit {
        kind,
        status,
        resource: Some("fixture".to_owned()),
        retry_at: Duration::from_secs(until_seconds),
    });
    reply
}

fn expect_one(
    completions: &[Completion],
    subscription: Subscription,
    result: Result<&[u8], ReadError>,
) {
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0].subscription, subscription);
    assert_eq!(
        completions[0].result.as_deref().map_err(Clone::clone),
        result
    );
}

#[test]
fn equivalent_reads_share_wire_work_and_only_the_last_cancellation_stops_it() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let owner = fixture.auth(
        rest("/user")
            .with_header("Accept", "json")
            .with_header("AUTHORIZATION", "fixture-secret"),
    );
    let peer = fixture.auth(
        rest("/user")
            .with_header("accept", "json")
            .with_header("authorization", "another-secret"),
    );
    assert_eq!(fixture.sends(), 1);
    let sent = fixture.sent(0);
    assert_eq!(sent.scope.lease(), Some(LeaseId(1)));
    assert_eq!(sent.request.headers().len(), 1);
    expect_one(
        &[fixture.core.cancel(owner).unwrap()],
        owner,
        Err(ReadError::Cancelled),
    );
    assert!(fixture.traffic.borrow().cancels.is_empty());
    expect_one(
        &fixture.reply(0, tagged(b"peer reply", "v1")),
        peer,
        Ok(b"peer reply"),
    );
    assert!(fixture.core.cancel(peer).is_none());

    let first = fixture.auth(rest("/user"));
    let last = fixture.auth(rest("/user"));
    assert_eq!(fixture.sends(), 2);
    fixture.core.cancel(first).unwrap();
    fixture.core.cancel(last).unwrap();
    assert_eq!(fixture.traffic.borrow().cancels, [fixture.sent(1).attempt]);
    let replacement = fixture.auth(rest("/user"));
    assert!(fixture.reply(1, tagged(b"late", "late")).is_empty());
    expect_one(
        &fixture.reply(2, tagged(b"replacement", "v2")),
        replacement,
        Ok(b"replacement"),
    );
}

#[test]
fn wire_identity_includes_origin_target_operation_kind_headers_body_and_response_limit() {
    let mut fixture = Harness::new(ReadPolicy::SHARING_ONLY);
    let base = graphql().with_header("Accept", "json");
    fixture.auth(base.clone());
    let mut different_port = base.clone();
    different_port.origin = Origin::new("https", "api.github.test", Some(443));
    fixture.auth(different_port);
    let mut different_target = base.clone();
    different_target.target = "/graphql?x=1".to_owned();
    fixture.auth(different_target);
    let mut different_operation = base.clone();
    different_operation.operation = "another".to_owned();
    fixture.auth(different_operation);
    let mut different_kind = base.clone();
    different_kind.kind = ReadKind::Rest;
    fixture.auth(different_kind);
    fixture.auth(base.clone().with_header("accept", "fixture+json"));
    let mut different_body = base.clone();
    different_body.body = Some(b"query {viewer{login}}".to_vec());
    fixture.auth(different_body);
    fixture.auth(base.clone().with_maximum_response_bytes(1024));
    let mut equivalent = base;
    equivalent.origin = Origin::new("HTTPS", "API.GITHUB.TEST", None);
    fixture.auth(equivalent);
    assert_eq!(fixture.sends(), 8);
    assert_eq!(fixture.sent(0).request.kind.method(), "POST");
    assert_eq!(fixture.sent(4).request.kind.method(), "GET");
}

#[test]
fn revalidation_reuses_body_and_updates_the_validator_and_lifetime() {
    let mut fixture = Harness::new(ReadPolicy {
        cache_lifetime: Duration::from_secs(10),
        ..ReadPolicy::STANDARD
    });
    let seed = fixture.auth(rest("/user"));
    let mut reply = response(200, b"same bytes");
    reply.cache.last_modified = Some("  fixture date  ".to_owned());
    expect_one(&fixture.reply(0, reply), seed, Ok(b"same bytes"));

    fixture.now(9);
    let middle = fixture.auth(rest("/user"));
    assert_eq!(
        fixture.sent(1).validator,
        Some(Validator::LastModified("fixture date".to_owned()))
    );
    let mut not_modified = response(304, b"ignored body");
    not_modified.cache.etag = Some("new etag".to_owned());
    expect_one(&fixture.reply(1, not_modified), middle, Ok(b"same bytes"));

    fixture.now(18);
    let warm = fixture.auth(rest("/user"));
    assert_eq!(
        fixture.sent(2).validator,
        Some(Validator::Etag("new etag".to_owned()))
    );
    expect_one(
        &fixture.reply(2, response(304, b"")),
        warm,
        Ok(b"same bytes"),
    );

    fixture.now(28);
    let expired = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(3).validator, None);
    expect_one(
        &fixture.reply(3, response(304, b"")),
        expired,
        Err(ReadError::UnmatchedNotModified),
    );
}

#[test]
fn not_modified_can_remove_the_cached_representation_after_serving_it() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"prior", "v1");
    let subscriber = fixture.auth(rest("/user"));
    let mut not_modified = response(304, b"");
    not_modified.cache.cache_control = Some("no-store".to_owned());
    expect_one(&fixture.reply(1, not_modified), subscriber, Ok(b"prior"));

    fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(2).validator, None);
}

#[test]
fn retention_respects_count_bytes_and_recent_usage() {
    let mut fixture = Harness::new(ReadPolicy {
        maximum_cached_responses: 2,
        maximum_cached_bytes: 5,
        ..ReadPolicy::STANDARD
    });
    fixture.seed("/a", b"AA", "a");
    fixture.seed("/b", b"BB", "b");
    let a = fixture.auth(rest("/a"));
    expect_one(&fixture.reply(2, response(304, b"")), a, Ok(b"AA"));
    fixture.seed("/c", b"CC", "c");
    let b = fixture.auth(rest("/b"));
    assert_eq!(fixture.sent(4).validator, None);
    expect_one(
        &fixture.reply(4, response(304, b"")),
        b,
        Err(ReadError::UnmatchedNotModified),
    );
    fixture.seed("/d", b"DDDD", "d");
    fixture.auth(rest("/a"));
    fixture.auth(rest("/c"));
    fixture.auth(rest("/d"));
    assert_eq!(fixture.sent(6).validator, None);
    assert_eq!(fixture.sent(7).validator, None);
    assert_eq!(
        fixture.sent(8).validator,
        Some(Validator::Etag("d".to_owned()))
    );
}

#[test]
fn uncacheable_replies_and_access_losses_do_not_leave_an_old_validator() {
    for (status, cache, body) in [
        (403, CacheHeaders::default(), &b"permission denied"[..]),
        (401, CacheHeaders::default(), &b""[..]),
        (404, CacheHeaders::default(), &b""[..]),
        (410, CacheHeaders::default(), &b""[..]),
        (200, CacheHeaders::default(), &b"no validator"[..]),
        (
            200,
            CacheHeaders {
                etag: Some("new".to_owned()),
                cache_control: Some("private, NO-STORE".to_owned()),
                ..CacheHeaders::default()
            },
            &b"body"[..],
        ),
        (
            200,
            CacheHeaders {
                etag: Some("new".to_owned()),
                vary: Some(" * ".to_owned()),
                ..CacheHeaders::default()
            },
            &b"body"[..],
        ),
        (
            200,
            CacheHeaders {
                etag: Some("new".to_owned()),
                ..CacheHeaders::default()
            },
            &b""[..],
        ),
    ] {
        let mut fixture = Harness::new(ReadPolicy::STANDARD);
        fixture.seed("/user", b"prior", "v1");
        let changing = fixture.auth(rest("/user"));
        let mut reply = response(status, body);
        reply.cache = cache;
        let result = if status == 200 {
            Ok(body)
        } else {
            Err(ReadError::HttpStatus(status))
        };
        expect_one(&fixture.reply(1, reply), changing, result);
        let checking = fixture.auth(rest("/user"));
        assert_eq!(fixture.sent(2).validator, None);
        expect_one(
            &fixture.reply(2, response(304, b"")),
            checking,
            Err(ReadError::UnmatchedNotModified),
        );
    }
}

#[test]
fn graph_ql_shares_unmodified_bytes_without_rest_retention() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let strict = fixture.auth(graphql());
    let partial = fixture.auth(graphql());
    let body = br#"{"data":{"viewer":{"login":"fixture"}},"errors":[{"type":"FORBIDDEN"}]}"#;
    let results = fixture.reply(0, tagged(body, "graphql-tag"));
    assert_eq!(results.len(), 2);
    expect_one(&results[..1], strict, Ok(body));
    expect_one(&results[1..], partial, Ok(body));
    fixture.auth(graphql());
    assert_eq!(fixture.sent(1).validator, None);
}

#[test]
fn reconnect_retires_old_leases_but_reuses_validators_and_replacement_drops_them() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"old account", "old");
    let public = fixture.subscribe(Partition::Anonymous, rest("/user"));
    assert_eq!(fixture.sent(1).scope.lease(), None);
    assert_eq!(fixture.sent(1).validator, None);
    let old = fixture.auth(rest("/user"));
    let old_scope = fixture.scope(Partition::Authenticated);

    let retired = fixture.core.install_credentials(credentials(1, 2)).unwrap();
    expect_one(&retired, old, Err(ReadError::Cancelled));
    assert_eq!(retired[0].scope, old_scope);
    assert!(!fixture.core.is_current(old_scope));
    assert_eq!(
        fixture.core.subscribe(old_scope, rest("/user")),
        Err(ReadError::Cancelled)
    );
    let resumed = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(3).scope.lease(), Some(LeaseId(2)));
    assert_eq!(
        fixture.sent(3).validator,
        Some(Validator::Etag("old".to_owned()))
    );
    assert!(fixture.reply(2, tagged(b"stale", "stale")).is_empty());
    expect_one(
        &fixture.reply(3, response(304, b"")),
        resumed,
        Ok(b"old account"),
    );

    let held = fixture.auth(rest("/user"));
    expect_one(
        &fixture.core.install_credentials(credentials(2, 3)).unwrap(),
        held,
        Err(ReadError::Cancelled),
    );
    assert!(
        fixture
            .core
            .retire_credentials(SessionIdentity(1))
            .is_empty()
    );
    let next = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(5).validator, None);
    assert!(fixture.reply(4, response(304, b"")).is_empty());
    expect_one(
        &fixture.reply(5, tagged(b"new account", "new")),
        next,
        Ok(b"new account"),
    );
    expect_one(
        &fixture.reply(1, tagged(b"public", "public")),
        public,
        Ok(b"public"),
    );

    fixture.core.retire_credentials(SessionIdentity(2));
    assert_eq!(fixture.core.scope(Partition::Authenticated), None);
    let still_public = fixture.subscribe(Partition::Anonymous, rest("/user"));
    assert_eq!(
        fixture.sent(6).validator,
        Some(Validator::Etag("public".to_owned()))
    );
    expect_one(
        &fixture.reply(6, response(304, b"")),
        still_public,
        Ok(b"public"),
    );
}

#[test]
fn detach_fences_old_scope_through_the_gap_and_preserves_same_account_revalidation() {
    // BackendXPCState.detach invalidates the physical peer while retaining the account.
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"account", "stable");
    let old = credentials(1, 1);
    let old_scope = fixture.scope(Partition::Authenticated);
    let gap_reply = fixture.auth(rest("/user"));
    let late_reply = fixture.auth(rest("/other"));
    let anonymous = fixture.subscribe(Partition::Anonymous, rest("/public"));

    let retired = fixture.core.detach_credentials(old);
    assert_eq!(retired.len(), 2);
    expect_one(&retired[..1], gap_reply, Err(ReadError::Cancelled));
    expect_one(&retired[1..], late_reply, Err(ReadError::Cancelled));
    assert_eq!(
        fixture.traffic.borrow().cancels,
        [fixture.sent(1).attempt, fixture.sent(2).attempt]
    );
    assert_eq!(fixture.core.scope(Partition::Authenticated), None);
    assert!(!fixture.core.is_current(old_scope));
    assert_eq!(
        fixture.core.subscribe(old_scope, rest("/user")),
        Err(ReadError::Cancelled)
    );
    assert!(matches!(
        fixture.core.install_credentials(old),
        Err(InstallationError::DetachedLease)
    ));
    assert!(fixture.reply(1, response(304, b"")).is_empty());
    assert!(fixture.core.reject_credentials(old).is_empty());
    assert_eq!(fixture.sends(), 4);

    let current = credentials(1, 2);
    fixture.core.install_credentials(current).unwrap();
    let fresh = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(4).scope.lease(), Some(current.lease));
    assert_eq!(
        fixture.sent(4).validator,
        Some(Validator::Etag("stable".to_owned()))
    );
    assert!(fixture.core.detach_credentials(old).is_empty());
    assert!(fixture.core.reject_credentials(old).is_empty());
    assert!(fixture.reply(2, response(401, b"old peer")).is_empty());
    expect_one(&fixture.reply(4, response(304, b"")), fresh, Ok(b"account"));
    expect_one(
        &fixture.reply(3, response(200, b"public")),
        anonymous,
        Ok(b"public"),
    );

    // A read invalidation changes its generation, while physical detach still applies.
    fixture.core.invalidate_partition(Partition::Authenticated);
    let held = fixture.auth(rest("/user"));
    expect_one(
        &fixture.core.detach_credentials(current),
        held,
        Err(ReadError::Cancelled),
    );
}

#[test]
fn detach_preserves_throttle_eligibility_and_sign_out_retires_detached_account_state() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"account", "stable");
    let old_scope = fixture.scope(Partition::Authenticated);
    let read = fixture.auth(rest("/throttle"));
    let limit = throttled(429, LimitKind::Secondary, 60);
    let expected = ReadError::RateLimited(limit.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(1, limit), read, Err(expected.clone()));
    fixture.core.detach_credentials(credentials(1, 1));
    fixture.now(58);
    assert_eq!(
        fixture.core.subscribe(old_scope, rest("/user")),
        Err(ReadError::Cancelled)
    );
    fixture.core.install_credentials(credentials(1, 2)).unwrap();
    let current = fixture.scope(Partition::Authenticated);
    fixture.now(59);
    assert_eq!(fixture.core.subscribe(current, graphql()), Err(expected));
    assert_eq!(fixture.sends(), 2);
    fixture.now(60);
    let read = fixture.auth(rest("/user"));
    assert_eq!(
        fixture.sent(2).validator,
        Some(Validator::Etag("stable".to_owned()))
    );
    expect_one(&fixture.reply(2, response(304, b"")), read, Ok(b"account"));

    fixture.auth(rest("/throttle"));
    fixture.reply(3, throttled(429, LimitKind::Secondary, 120));
    fixture.core.detach_credentials(credentials(1, 2));
    fixture.core.retire_credentials(SessionIdentity(1));
    fixture.core.install_credentials(credentials(2, 3)).unwrap();
    let read = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(4).validator, None);
    expect_one(&fixture.reply(4, response(200, b"new")), read, Ok(b"new"));
}

#[test]
fn rejection_of_current_installation_retires_account_and_requires_new_identity() {
    // BackendXPCState.reject checks both credential object and account generation.
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"retired", "retired");
    let old = credentials(1, 1);
    fixture.core.detach_credentials(old);
    let active = credentials(1, 2);
    fixture.core.install_credentials(active).unwrap();
    let unauthorized = fixture.auth(rest("/rejected"));
    let held = fixture.auth(rest("/user"));
    expect_one(
        &fixture.reply(1, response(401, b"revoked")),
        unauthorized,
        Err(ReadError::HttpStatus(401)),
    );
    assert!(fixture.core.reject_credentials(old).is_empty());
    assert!(
        fixture
            .core
            .is_current(fixture.scope(Partition::Authenticated))
    );
    expect_one(
        &fixture.core.reject_credentials(active),
        held,
        Err(ReadError::Cancelled),
    );
    assert_eq!(fixture.core.scope(Partition::Authenticated), None);
    assert!(matches!(
        fixture.core.install_credentials(credentials(1, 3)),
        Err(InstallationError::RejectedSession),
    ));
    fixture.core.install_credentials(credentials(2, 4)).unwrap();
    let read = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(3).validator, None);
    assert!(fixture.reply(2, response(304, b"")).is_empty());
    expect_one(
        &fixture.reply(3, response(200, b"replacement")),
        read,
        Ok(b"replacement"),
    );
}

#[test]
fn selective_invalidation_blocks_stale_304_without_retiring_other_reads() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"old", "old");
    fixture.seed("/other", b"other", "other");
    let invalidated = fixture.auth(rest("/user"));
    let preserved = fixture.auth(rest("/other"));
    let scope = fixture.scope(Partition::Authenticated);
    let cancelled = fixture
        .core
        .invalidate_authenticated(scope, |request| request.target == "/user");
    expect_one(&cancelled, invalidated, Err(ReadError::Cancelled));
    assert_eq!(fixture.traffic.borrow().cancels, [fixture.sent(2).attempt]);

    let fresh = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(4).validator, None);
    expect_one(
        &fixture.reply(4, tagged(b"fresh", "fresh")),
        fresh,
        Ok(b"fresh"),
    );
    assert!(fixture.reply(2, response(304, b"")).is_empty());
    expect_one(
        &fixture.reply(3, response(304, b"")),
        preserved,
        Ok(b"other"),
    );
    fixture.auth(rest("/user"));
    assert_eq!(
        fixture.sent(5).validator,
        Some(Validator::Etag("fresh".to_owned()))
    );

    fixture.core.invalidate_partition(Partition::Authenticated);
    assert!(!fixture.core.is_current(scope));
    let new_flight = fixture.auth(rest("/user"));
    assert!(
        fixture
            .core
            .invalidate_authenticated(scope, |_| true)
            .is_empty()
    );
    assert_eq!(fixture.sent(6).validator, None);
    expect_one(
        &fixture.reply(6, tagged(b"new", "new")),
        new_flight,
        Ok(b"new"),
    );
}

#[test]
fn primary_throttle_is_kind_scoped_and_resumes_at_the_exact_deadline() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let subscriber = fixture.auth(rest("/user"));
    let limit = throttled(429, LimitKind::Primary, 60);
    let expected = ReadError::RateLimited(limit.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(0, limit), subscriber, Err(expected.clone()));
    assert_eq!(fixture.core.next_retry_at(), None);
    fixture.now(59);
    let auth = fixture.scope(Partition::Authenticated);
    assert_eq!(fixture.core.subscribe(auth, rest("/other")), Err(expected));
    assert_eq!(fixture.sends(), 1);

    fixture.auth(graphql());
    fixture.subscribe(Partition::Anonymous, rest("/user"));
    let mut other_origin = rest("/user");
    other_origin.origin = Origin::new("https", "enterprise.github.test", None);
    fixture.auth(other_origin);
    assert_eq!(fixture.sends(), 4);
    fixture.now(60);
    fixture.auth(rest("/other"));
    assert_eq!(fixture.sends(), 5);
}

#[test]
fn secondary_throttle_spans_read_kinds_and_survives_reconnect_only() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let auth = fixture.scope(Partition::Authenticated);
    let subscriber = fixture.auth(graphql());
    let limit = throttled(200, LimitKind::Secondary, 60);
    let expected = ReadError::RateLimited(limit.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(0, limit), subscriber, Err(expected.clone()));
    assert_eq!(
        fixture.core.subscribe(auth, rest("/user")),
        Err(expected.clone())
    );
    fixture.core.invalidate_partition(Partition::Authenticated);
    fixture.core.install_credentials(credentials(1, 2)).unwrap();
    assert_eq!(
        fixture
            .core
            .subscribe(fixture.scope(Partition::Authenticated), rest("/user")),
        Err(expected),
    );
    assert_eq!(fixture.sends(), 1);
    fixture.subscribe(Partition::Anonymous, rest("/user"));
    fixture.core.install_credentials(credentials(2, 3)).unwrap();
    fixture.auth(rest("/user"));
    assert_eq!(fixture.sends(), 3);
}

#[test]
fn short_throttle_retries_once_and_ignores_duplicate_attempt_completions() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    fixture.seed("/user", b"prior", "v1");
    let owner = fixture.auth(rest("/user"));
    assert!(
        fixture
            .reply(1, throttled(429, LimitKind::Secondary, 2))
            .is_empty()
    );
    assert_eq!(fixture.core.next_retry_at(), Some(Duration::from_secs(2)));
    fixture.now(1);
    assert!(fixture.core.wake_retries().is_empty());
    let peer = fixture.auth(rest("/user"));
    assert_eq!(fixture.sends(), 2);
    fixture.core.cancel(owner).unwrap();
    fixture.now(2);
    assert!(fixture.core.wake_retries().is_empty());
    assert_eq!(fixture.core.next_retry_at(), None);
    assert_eq!(
        fixture.sent(2).validator,
        Some(Validator::Etag("v1".to_owned()))
    );
    assert_ne!(fixture.sent(1).attempt, fixture.sent(2).attempt);
    assert!(fixture.reply(1, tagged(b"duplicate", "stale")).is_empty());
    let limit = throttled(429, LimitKind::Secondary, 3);
    let expected = ReadError::RateLimited(limit.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(2, limit), peer, Err(expected));
    fixture.now(3);
    assert!(fixture.core.wake_retries().is_empty());
    assert_eq!(fixture.sends(), 3);
}

#[test]
fn already_eligible_throttle_dispatches_its_retry_without_a_timer() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let subscriber = fixture.auth(graphql());
    assert!(
        fixture
            .reply(0, throttled(200, LimitKind::Primary, 0))
            .is_empty()
    );
    assert_eq!(fixture.sends(), 2);
    assert_eq!(fixture.core.next_retry_at(), None);
    assert_ne!(fixture.sent(0).attempt, fixture.sent(1).attempt);
    expect_one(
        &fixture.reply(1, response(200, b"recovered")),
        subscriber,
        Ok(b"recovered"),
    );
}

#[test]
fn cancellation_and_replacement_prevent_pending_retry_sends() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let subscriber = fixture.auth(rest("/user"));
    fixture.reply(0, throttled(429, LimitKind::Primary, 1));
    expect_one(
        &[fixture.core.cancel(subscriber).unwrap()],
        subscriber,
        Err(ReadError::Cancelled),
    );
    assert_eq!(fixture.core.next_retry_at(), None);
    fixture.now(1);
    fixture.core.wake_retries();
    assert_eq!(fixture.sends(), 1);

    let subscriber = fixture.auth(rest("/user"));
    fixture.reply(1, throttled(429, LimitKind::Primary, 2));
    expect_one(
        &fixture.core.install_credentials(credentials(2, 2)).unwrap(),
        subscriber,
        Err(ReadError::Cancelled),
    );
    fixture.now(2);
    assert!(fixture.core.wake_retries().is_empty());
    assert_eq!(fixture.sends(), 2);
    assert!(
        fixture
            .reply(1, throttled(429, LimitKind::Secondary, 60))
            .is_empty()
    );
    fixture.auth(graphql());
    assert_eq!(fixture.sends(), 3);
}

#[test]
fn extended_throttle_can_defer_an_already_scheduled_retry() {
    let mut fixture = Harness::new(ReadPolicy::STANDARD);
    let rest = fixture.auth(rest("/user"));
    let graph = fixture.auth(graphql());
    assert!(
        fixture
            .reply(0, throttled(429, LimitKind::Primary, 1))
            .is_empty()
    );
    let secondary = throttled(403, LimitKind::Secondary, 60);
    let expected = ReadError::RateLimited(secondary.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(1, secondary), graph, Err(expected.clone()));
    fixture.now(1);
    expect_one(&fixture.core.wake_retries(), rest, Err(expected));
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn sharing_only_disables_retention_and_retry_and_transport_failure_stays_distinct() {
    let mut fixture = Harness::new(ReadPolicy::SHARING_ONLY);
    fixture.seed("/user", b"body", "v1");
    let subscriber = fixture.auth(rest("/user"));
    assert_eq!(fixture.sent(1).validator, None);
    let attempt = fixture.sent(1).attempt;
    expect_one(
        &fixture.core.complete(attempt, Err(TransportFailure)),
        subscriber,
        Err(ReadError::Transport(TransportFailure)),
    );
    let next = fixture.auth(rest("/user"));
    let limit = throttled(429, LimitKind::Primary, 1);
    let expected = ReadError::RateLimited(limit.rate_limit.clone().unwrap());
    expect_one(&fixture.reply(2, limit), next, Err(expected));
    assert_eq!(fixture.core.next_retry_at(), None);
}
