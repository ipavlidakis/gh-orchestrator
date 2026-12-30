use super::*;

mod read_limits;

struct Fixture {
    handle: *mut Bridge,
    scope: Scope,
}

impl Fixture {
    fn new() -> Self {
        Self::with_mode(0)
    }

    fn with_mode(mode: u64) -> Self {
        let id = |low| Id { high: 0, low };
        let scope = Scope {
            runtime: id(1),
            account: id(2),
            lease: id(3),
        };
        let handle = gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        );
        assert!(!handle.is_null());
        let fixture = Self { handle, scope };
        assert_eq!(fixture.send(1, mode, 54321, &[], &[], 0), OK);
        fixture
    }

    fn send(&self, tag: u32, token: u64, code: u32, headers: &[u8], body: &[u8], time: u64) -> u32 {
        self.send_scoped(self.scope, tag, token, code, headers, body, time)
    }

    #[allow(clippy::too_many_arguments)]
    fn send_scoped(
        &self,
        scope: Scope,
        tag: u32,
        token: u64,
        code: u32,
        headers: &[u8],
        body: &[u8],
        time: u64,
    ) -> u32 {
        let bytes = |data: &[u8]| Bytes {
            bytes: data.as_ptr(),
            count: data.len() as u32,
        };
        let command = Command {
            scope,
            tag,
            token,
            code,
            instant_ms: time,
            unix_ms: 10_000_000 + time,
            headers: bytes(headers),
            body: bytes(body),
        };
        unsafe { gh_bridge_apply(self.handle, &command) }
    }

    fn next(&self) -> Option<(Event, Vec<u8>)> {
        let mut event = Event::default();
        let initial = unsafe { gh_bridge_next(self.handle, &mut event, std::ptr::null_mut(), 0) };
        match initial {
            EMPTY => None,
            OK => Some((event, Vec::new())),
            SMALL => {
                let mut payload = vec![0; event.count as usize];
                assert_eq!(
                    unsafe {
                        gh_bridge_next(
                            self.handle,
                            &mut event,
                            payload.as_mut_ptr(),
                            payload.len() as u32,
                        )
                    },
                    OK
                );
                Some((event, payload))
            }
            status => panic!("unexpected status {status}"),
        }
    }

    fn state(&self) -> State {
        let mut state = State::default();
        assert_eq!(unsafe { gh_bridge_state(self.handle, &mut state) }, OK);
        state
    }

    fn start(&self, operation: u64) -> Event {
        assert_eq!(self.send(5, operation, 0, &[], &[], 0), OK);
        let (event, payload) = self.next().unwrap();
        assert_eq!(event.tag, 1);
        assert_eq!(&payload[..event.value as usize], b"/user");
        assert!(self.next().is_none());
        event
    }
}

unsafe extern "C" fn settings_conversion(
    _: *mut std::ffi::c_void,
    _: u64,
    tag: u32,
    first: Bytes,
    second: Bytes,
    _output: *mut u8,
    _capacity: u32,
    result: *mut settings::PlatformResult,
) -> u32 {
    let first = unsafe { first.view(MAX_BODY).unwrap() };
    if tag == 1 && first == b"2026-10-10T00:00:00.123Z" {
        unsafe {
            result.write(settings::PlatformResult {
                value: 1_791_590_400,
                nanos: 123_000_000,
                count: 0,
            });
        }
        return OK;
    }
    if tag != 3 {
        return INVALID;
    }
    let second = unsafe { second.view(MAX_BODY).unwrap() };
    let order = match first.cmp(second) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    unsafe {
        result.write(settings::PlatformResult {
            value: order,
            nanos: 0,
            count: 0,
        });
    }
    OK
}

fn settings_command(
    fixture: &Fixture,
    scope: Scope,
    tag: u32,
    token: u64,
    code: u32,
    body: &[u8],
) -> u32 {
    settings_command_with_headers(fixture, scope, tag, token, code, &[], body)
}

fn settings_command_with_headers(
    fixture: &Fixture,
    scope: Scope,
    tag: u32,
    token: u64,
    code: u32,
    headers: &[u8],
    body: &[u8],
) -> u32 {
    let command = Command {
        scope,
        token,
        instant_ms: 0,
        unix_ms: 0,
        tag,
        code,
        headers: Bytes {
            bytes: headers.as_ptr(),
            count: headers.len() as u32,
        },
        body: Bytes {
            bytes: body.as_ptr(),
            count: body.len() as u32,
        },
    };
    unsafe {
        gh_bridge_apply_with_settings(
            fixture.handle,
            &command,
            Some(settings_conversion),
            std::ptr::null_mut(),
        )
    }
}

#[test]
fn integrated_runtime_wakes_at_the_scheduler_deadline_and_disarms_on_detach() {
    let scope = Scope {
        runtime: Id { high: 0, low: 1 },
        account: Id { high: 0, low: 2 },
        lease: Id { high: 0, low: 3 },
    };
    let fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    let send = |tag, token, code, body: &[u8], instant_ms| {
        let command = Command {
            scope,
            tag,
            token,
            code,
            instant_ms,
            unix_ms: 10_000_000 + instant_ms,
            headers: Bytes {
                bytes: std::ptr::null(),
                count: 0,
            },
            body: Bytes {
                bytes: body.as_ptr(),
                count: body.len() as u32,
            },
        };
        unsafe {
            gh_bridge_apply_with_settings(
                fixture.handle,
                &command,
                Some(settings_conversion),
                std::ptr::null_mut(),
            )
        }
    };
    assert_eq!(send(1, 7, 54321, &[], 100), OK);
    let mut configuration = Vec::new();
    for id in [1u128, 2] {
        configuration.extend(id.to_be_bytes());
        configuration.extend(1u64.to_be_bytes());
    }
    configuration.extend([2, 50]);
    configuration.extend(15u64.to_be_bytes());
    configuration.push(1);
    dashboard::text(&mut configuration, "fixture/project").unwrap();
    configuration.extend([0, 0]);
    assert_eq!(send(19, 1, 0, &configuration, 100), OK);
    let initial = fixture.next().unwrap().0;
    assert_eq!(initial.tag, 1);
    assert_eq!(fixture.next().unwrap().0.tag, 3);
    let page =
        br#"{"data":{"search":{"issueCount":0,"pageInfo":{"hasNextPage":false},"nodes":[]}}}"#;
    assert_eq!(send(7, initial.token, 200, page, 101), OK);
    assert_eq!(fixture.state().wake_ms, 15_100);
    assert_eq!(send(8, 0, 0, &[], 15_099), OK);
    assert!(fixture.next().is_none());
    assert_eq!(send(8, 0, 0, &[], 15_100), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 1);
    assert_eq!(fixture.state().wake_ms, 30_100);
    assert_eq!(send(2, 0, 0, &[], 15_101), OK);
    assert_eq!(fixture.state().wake_ms, 0);
}

fn settings_fixture() -> Fixture {
    let id = |low| Id { high: 0, low };
    let scope = Scope {
        runtime: id(1),
        account: id(2),
        lease: id(3),
    };
    let handle = gh_bridge_create(
        2,
        size_of::<Command>() as u32,
        size_of::<Event>() as u32,
        scope.runtime,
    );
    assert!(!handle.is_null());
    let fixture = Fixture { handle, scope };
    assert_eq!(fixture.send(1, 2, 54321, &[], &[], 0), INVALID);
    assert_eq!(settings_command(&fixture, scope, 1, 2, 54321, &[]), OK);
    fixture
}

#[test]
fn github_origin_requires_full_install_and_cannot_switch_across_leases() {
    let scope = Scope {
        runtime: Id { high: 0, low: 1 },
        account: Id { high: 0, low: 2 },
        lease: Id { high: 0, low: 3 },
    };
    let fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    let features = actions_writes::INSTALL_FLAG
        | logs::INSTALL_FLAG
        | dashboard_details::INSTALL_FLAG
        | viewer_writes::INSTALL_FLAG
        | viewer::FRESH_READS_INSTALL_FLAG;
    let github = 7 | features | GITHUB_API_INSTALL_FLAG;
    let loopback = 7 | features;
    for (mode, code) in [
        (github, 54321),
        (loopback, 0),
        (7 | GITHUB_API_INSTALL_FLAG, 0),
    ] {
        assert_eq!(
            settings_command(&fixture, scope, 1, mode, code, &[]),
            INVALID
        );
    }
    assert_eq!(settings_command(&fixture, scope, 1, github, 0, &[]), OK);
    let replacement = Scope {
        lease: Id { high: 0, low: 4 },
        ..scope
    };
    assert_eq!(
        settings_command(&fixture, replacement, 1, loopback, 54321, &[]),
        INVALID
    );
    assert_eq!(settings_command(&fixture, scope, 5, 1, 0, &[]), OK);
    let (request, target) = fixture.next().unwrap();
    assert_eq!(
        (request.tag, request.code, target.as_slice()),
        (1, 0, b"/user".as_slice())
    );
    assert_eq!(
        settings_command(&fixture, replacement, 1, github, 0, &[]),
        OK
    );
    assert_eq!(fixture.next().unwrap().0.tag, 2);
    assert_eq!(fixture.next().unwrap().0.tag, 3);
    assert!(fixture.next().is_none());

    let loopback_fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    assert_eq!(
        settings_command(&loopback_fixture, scope, 1, loopback, 54321, &[]),
        OK
    );
    assert_eq!(
        settings_command(&loopback_fixture, replacement, 1, github, 0, &[]),
        INVALID
    );
    assert_eq!(
        settings_command(&loopback_fixture, replacement, 1, loopback, 54322, &[]),
        INVALID
    );
}

#[test]
fn github_viewers_open_without_listing_and_cancel_only_their_own_reads() {
    let id = |low| Id { high: 0, low };
    let scope = Scope {
        runtime: id(1),
        account: id(2),
        lease: id(3),
    };
    let fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    let github = 7
        | GITHUB_API_INSTALL_FLAG
        | actions_writes::INSTALL_FLAG
        | logs::INSTALL_FLAG
        | dashboard_details::INSTALL_FLAG
        | viewer_writes::INSTALL_FLAG
        | viewer::FRESH_READS_INSTALL_FLAG;
    assert_eq!(send(1, github, 0, &[]), OK);

    let generation = [0; 24];
    let bind = |number: i64| {
        let mut bytes = generation.to_vec();
        bytes.extend_from_slice(b"\x00\x07octocat\x00\x0bexample.app");
        bytes.extend_from_slice(&number.to_be_bytes());
        bytes
    };
    for (binding, number) in [(1, 41), (2, 42)] {
        assert_eq!(send(14, binding, 13, &bind(number)), OK);
        let terminal = fixture.next().unwrap().0;
        assert_eq!(
            (terminal.tag, terminal.token, terminal.code),
            (3, binding, 0)
        );
    }
    assert!(fixture.next().is_none());

    let checks = |binding: u64| {
        let mut bytes = binding.to_be_bytes().to_vec();
        bytes.extend_from_slice(&generation);
        bytes.push(0);
        bytes
    };
    assert_eq!(send(14, 3, 4, &checks(1)), OK);
    let (a, a_data) = fixture.next().unwrap();
    assert_eq!((a.tag, a.code), (LARGE_START, 3));
    assert!(String::from_utf8_lossy(&a_data).contains("\"number\":41"));
    assert_eq!(send(14, 4, 4, &checks(2)), OK);
    let (b, b_data) = fixture.next().unwrap();
    assert_eq!((b.tag, b.code), (LARGE_START, 3));
    assert!(String::from_utf8_lossy(&b_data).contains("\"number\":42"));
    assert_ne!(a.token, b.token);

    assert_eq!(send(14, 0, 3, &1_u64.to_be_bytes()), OK);
    let abort = fixture.next().unwrap().0;
    let cancelled = fixture.next().unwrap().0;
    assert_eq!((abort.tag, abort.token), (2, a.token));
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 3, 1));
    assert_eq!(send(14, 5, 4, &checks(1)), STALE);
    let page = br#"{"data":{"repository":{"pullRequest":{"headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","commits":{"nodes":[{"commit":{"statusCheckRollup":null}}]}}}}}"#;
    assert_eq!(send(7, a.token, 200, page), STALE);
    assert_eq!(send(7, b.token, 200, page), OK);
    let finished = fixture.next().unwrap().0;
    assert_eq!((finished.tag, finished.token, finished.code), (3, 4, 0));
    assert!(fixture.next().is_none());

    let replacement = Scope {
        account: id(5),
        lease: id(6),
        ..scope
    };
    assert_eq!(
        settings_command(&fixture, replacement, 1, github, 0, &[]),
        OK
    );
    assert_eq!(
        settings_command(&fixture, replacement, 14, 6, 4, &checks(2)),
        STALE
    );
    assert!(fixture.next().is_none());
}

#[test]
fn integrated_fixture_routes_interleaved_settings_and_account_reads_on_one_lease() {
    let id = |low| Id { high: 0, low };
    let scope = Scope {
        runtime: id(1),
        account: id(2),
        lease: id(3),
    };
    let fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(fixture.send(1, 7, 54321, &[], &[], 0), INVALID);
    assert_eq!(send(1, 7, 54321, &[]), OK);
    assert_eq!(
        send(11, 1, 0, &dashboard_listing("fixture/project")),
        INVALID
    );

    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    let (settings, _) = fixture.next().unwrap();
    assert_eq!(send(5, 2, 0, &[]), OK);
    let (user, target) = fixture.next().unwrap();
    assert_eq!(target, b"/user");
    assert_eq!(send(6, 1, 0, &[]), OK);
    let (abort, _) = fixture.next().unwrap();
    assert_eq!((abort.tag, abort.token), (2, settings.token));
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 1, 1));
    assert_eq!(send(7, settings.token, 200, b"[]"), STALE);
    assert_eq!(send(7, user.token, 200, br#"{"login":"fixture"}"#), OK);
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 2, 0));
    assert_eq!(bytes, br#"{"login":"fixture"}"#);
    assert!(fixture.next().is_none());
}

#[test]
fn settings_effects_coalesce_discovery_and_keep_waiter_and_scope_identity() {
    let fixture = settings_fixture();
    let scope = fixture.scope;
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(fixture.send(13, 1, 0, &[], &[1, 0], 0), INVALID);
    assert_eq!(send(5, 1, 0, &[]), INVALID);
    assert_eq!(
        send(11, 1, 0, &dashboard_listing("fixture/project")),
        INVALID
    );
    assert_eq!(send(13, 1, 0, &[1, 0, 0]), INVALID);
    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    let (attempt, target) = fixture.next().unwrap();
    assert_eq!((attempt.tag, attempt.code), (LARGE_START, 0));
    assert_eq!(&target, b"/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=1");
    assert_eq!(send(13, 2, 0, &[1, 4]), OK);
    assert!(fixture.next().is_none());
    assert_eq!(send(6, 1, 0, &[]), OK);
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 1, 1));
    assert!(fixture.next().is_none());
    assert_eq!(
        send(
            7,
            attempt.token,
            200,
            br#"[{"full_name":"z/y"},{"full_name":"a/b"}]"#
        ),
        OK
    );
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 2, 0));
    assert!(terminal.scope == scope);
    assert_eq!(bytes, b"\x01\x00\x00\x00\x00\x02\x00\x03a/b\x00\x03z/y");
    assert_eq!(send(13, 3, 0, &[1, 5]), OK);
    let (unavailable, _) = fixture.next().unwrap();
    assert_eq!(
        (unavailable.tag, unavailable.token, unavailable.code),
        (3, 3, 2)
    );
    assert!(fixture.next().is_none());
    assert_eq!(
        (
            fixture.state().entered,
            fixture.state().attempts,
            fixture.state().terminal
        ),
        (3, 1, 3)
    );
}

#[test]
fn settings_replacement_aborts_old_subscriber_and_rejects_late_reply() {
    let fixture = settings_fixture();
    let old = fixture.scope;
    assert_eq!(settings_command(&fixture, old, 13, 1, 0, &[1, 0]), OK);
    let (attempt, _) = fixture.next().unwrap();
    let next = Scope {
        account: Id { high: 0, low: 4 },
        lease: Id { high: 0, low: 5 },
        ..old
    };
    assert_eq!(settings_command(&fixture, next, 1, 2, 54321, &[]), OK);
    let (abort, _) = fixture.next().unwrap();
    assert_eq!((abort.tag, abort.token), (2, attempt.token));
    assert!(abort.scope == old);
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 1, 1));
    assert!(cancelled.scope == old);
    assert_eq!(
        settings_command(&fixture, old, 7, attempt.token, 200, b"invalid"),
        STALE
    );
    assert_eq!(settings_command(&fixture, next, 13, 2, 0, &[1, 0]), OK);
    let (attempt, _) = fixture.next().unwrap();
    assert!(attempt.scope == next);
    assert_eq!(
        settings_command(
            &fixture,
            next,
            7,
            attempt.token,
            403,
            br#"{"message":"access denied"}"#
        ),
        OK
    );
    let (failure, _) = fixture.next().unwrap();
    assert_eq!(
        (failure.tag, failure.token, failure.code, failure.value),
        (3, 2, 13, 403)
    );
    assert!(failure.scope == next);
}

fn dashboard_listing(repository: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(1u128.to_be_bytes());
    body.extend(1u64.to_be_bytes());
    body.extend([2, 50, u8::from(!repository.is_empty())]);
    if !repository.is_empty() {
        body.extend((repository.len() as u16).to_be_bytes());
        body.extend(repository.as_bytes());
    }
    body
}

#[test]
fn dashboard_secondary_429_defers_without_another_http_attempt() {
    let fixture = Fixture::with_mode(1);
    let listing = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(11, 1, 0, &[], &listing, 0), OK);
    let (attempt, _) = fixture.next().unwrap();
    let headers = b"x-ratelimit-resource:graphql\nx-ratelimit-remaining:4998\nretry-after:30\n";
    let body = br#"{"message":"You have exceeded a secondary rate limit."}"#;
    assert_eq!(fixture.send(7, attempt.token, 429, headers, body, 0), OK);
    let terminal = fixture.next().unwrap().0;
    assert_eq!(
        (terminal.tag, terminal.code, terminal.value),
        (3, 6, 10_030_000)
    );
    assert_eq!(fixture.send(11, 2, 0, &[], &listing, 29_999), OK);
    let deferred = fixture.next().unwrap().0;
    assert_eq!(
        (deferred.tag, deferred.code, deferred.value),
        (3, 6, 10_030_000)
    );
    assert_eq!(fixture.state().attempts, 1);
    assert_eq!(fixture.send(11, 3, 0, &[], &listing, 30_000), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 1);
}

#[test]
fn dashboard_cancelled_page_cannot_publish_or_plan_another_page() {
    let fixture = Fixture::with_mode(1);
    let listing = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(11, 1, 0, &[], &listing, 0), OK);
    let (attempt, _) = fixture.next().unwrap();
    assert_eq!(fixture.send(6, 1, 0, &[], &[], 1), OK);
    let (abort, _) = fixture.next().unwrap();
    assert_eq!((abort.tag, abort.token), (2, attempt.token));
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 1, 1));
    let page = br#"{"data":{"search":{"issueCount":2,"pageInfo":{"hasNextPage":true,"endCursor":"next"},"nodes":[]}}}"#;
    assert_eq!(fixture.send(7, attempt.token, 200, &[], page, 2), STALE);
    assert!(fixture.next().is_none());
    assert_eq!((fixture.state().attempts, fixture.state().terminal), (1, 1));
}

#[test]
fn dashboard_held_page_is_retired_at_account_replacement() {
    let mut fixture = Fixture::with_mode(1);
    let mut listing = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(11, 1, 0, &[], &listing, 0), OK);
    let (attempt, _) = fixture.next().unwrap();
    let old = fixture.scope;
    fixture.scope.account.low += 1;
    fixture.scope.lease.low += 1;
    assert_eq!(fixture.send(1, 1, 54321, &[], &[], 1), OK);
    let (abort, _) = fixture.next().unwrap();
    assert_eq!(
        (abort.tag, abort.token, abort.scope.account.low),
        (2, attempt.token, old.account.low)
    );
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!(
        (cancelled.tag, cancelled.code, cancelled.scope.account.low),
        (3, 1, old.account.low)
    );
    let page =
        br#"{"data":{"search":{"issueCount":0,"pageInfo":{"hasNextPage":false},"nodes":[]}}}"#;
    assert_eq!(
        fixture.send_scoped(old, 7, attempt.token, 200, &[], page, 2),
        STALE
    );
    assert!(fixture.next().is_none());

    listing[16..24].copy_from_slice(&2u64.to_be_bytes());
    assert_eq!(fixture.send(11, 2, 0, &[], &listing, 3), OK);
    let fresh = fixture.next().unwrap().0;
    assert_eq!(fixture.send(7, fresh.token, 200, &[], page, 4), OK);
    let (published, bytes) = fixture.next().unwrap();
    assert_eq!(
        (published.tag, published.code, published.scope.account.low),
        (3, 0, fixture.scope.account.low)
    );
    assert_eq!(bytes, [0; 4]);
    assert_eq!((fixture.state().attempts, fixture.state().terminal), (2, 2));
}

#[test]
fn dashboard_http_200_limit_keeps_graphql_deadline_and_resumes_at_eligibility() {
    let fixture = Fixture::with_mode(1);
    let body = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(1, 0, 54321, &[], &[], 0), INVALID);
    assert_eq!(fixture.send(5, 1, 0, &[], &[], 0), INVALID);
    assert_eq!(fixture.send(11, 1, 0, &[], &body, 0), OK);
    let (attempt, payload) = fixture.next().unwrap();
    assert_eq!((attempt.tag, attempt.code), (1, 3));
    assert_eq!(&payload[..attempt.value as usize], b"/graphql");
    assert_eq!(fixture.send(11, 2, 0, &[], &body, 0), FULL);
    let limit = br#"{"errors":[{"extensions":{"code":"rate_limited"}}]}"#;
    let headers = b"x-ratelimit-resource:graphql\nx-ratelimit-reset:10006\n";
    assert_eq!(fixture.send(7, attempt.token, 200, headers, limit, 0), OK);
    let result = fixture.next().unwrap().0;
    assert_eq!((result.tag, result.code, result.value), (3, 11, 10_006_000));
    assert_eq!(fixture.send(11, 2, 0, &[], &body, 5_999), OK);
    let result = fixture.next().unwrap().0;
    assert_eq!((result.tag, result.code, result.value), (3, 11, 10_006_000));
    assert_eq!(fixture.state().attempts, 1);
    assert_eq!(
        fixture.send(11, 3, 0, &[], &dashboard_listing(""), 5_999),
        OK
    );
    let (empty, payload) = fixture.next().unwrap();
    assert_eq!((empty.tag, empty.code), (3, 0));
    assert_eq!(payload, [0; 4]);
    assert_eq!(fixture.send(11, 4, 0, &[], &body, 6_000), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 1);
    assert_eq!(fixture.state().attempts, 2);
}

#[test]
fn dashboard_http_date_defers_until_the_absolute_retry_instant() {
    let fixture = Fixture::with_mode(1);
    let listing = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(11, 1, 0, &[], &listing, 0), OK);
    let (attempt, _) = fixture.next().unwrap();
    let headers = b"retry-after:Thu, 01 Jan 1970 02:46:46 GMT\n";
    assert_eq!(fixture.send(7, attempt.token, 403, headers, b"{}", 250), OK);
    let throttle = fixture.next().unwrap().0;
    assert_eq!(
        (throttle.tag, throttle.code, throttle.value),
        (3, 6, 10_006_000)
    );

    assert_eq!(fixture.send(11, 2, 0, &[], &listing, 5_999), OK);
    let deferred = fixture.next().unwrap().0;
    assert_eq!(
        (deferred.tag, deferred.code, deferred.value),
        (3, 6, 10_006_000)
    );
    assert_eq!(fixture.state().attempts, 1);
    assert_eq!(fixture.send(11, 3, 0, &[], &listing, 6_000), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 1);
    assert_eq!(fixture.state().attempts, 2);
}

#[test]
fn retry_after_dates_preserve_reset_permission_and_malformed_header_precedence() {
    let now = 1_709_164_800_000;
    let classify = |status, headers: &[u8], body: &[u8]| {
        http::response(status, ReadKind::Rest, headers, body, 50, now)
            .unwrap()
            .rate_limit
    };
    let later = b"retry-after:Thu, 29 Feb 2024 00:01:00 GMT\nx-ratelimit-remaining:0\nx-ratelimit-reset:1709164890\n";
    let limit = classify(429, later, b"{}").unwrap();
    assert_eq!(
        (limit.kind, limit.retry_at),
        (LimitKind::Primary, Duration::from_millis(90_050))
    );
    assert!(classify(403, later, br#"{"message":"Forbidden"}"#).is_none());

    let past = b"retry-after:Wed, 28 Feb 2024 23:59:59 GMT\n";
    assert_eq!(
        classify(429, past, b"{}").unwrap().retry_at,
        Duration::from_millis(50)
    );
    let malformed = b"retry-after:Thu, 30 Feb 2024 00:01:00 GMT\n";
    assert!(classify(403, malformed, b"{}").is_none());
    assert_eq!(
        classify(429, malformed, b"{}").unwrap().retry_at,
        Duration::from_millis(60_050)
    );
}

#[test]
fn graphql_explicit_secondary_markers_win_and_row_permission_passes_through() {
    let classify = |data: &[u8]| {
        http::response(200, ReadKind::GraphQl, &[], data, 0, 0)
            .unwrap()
            .rate_limit
            .map(|limit| limit.kind)
    };
    assert_eq!(
        classify(br#"{"errors":[{"type":"RaTe_LiMiTeD"}]}"#),
        Some(LimitKind::Primary)
    );
    assert_eq!(
        classify(br#"{"errors":[{"type":"RATE_LIMITED"},{"extensions":{"type":"secondary_rate_limited"}}]}"#),
        Some(LimitKind::Secondary)
    );
    assert_eq!(
        classify(br#"{"errors":[{"type":"FORBIDDEN","message":"Row restricted","path":["search","nodes",1]}]}"#),
        None
    );
}

#[test]
fn dashboard_permission_403_does_not_retry_or_install_a_throttle() {
    let fixture = Fixture::with_mode(1);
    let listing = dashboard_listing("fixture/project");
    assert_eq!(fixture.send(11, 1, 0, &[], &listing, 0), OK);
    let (attempt, request) = fixture.next().unwrap();
    let exhausted = b"x-ratelimit-resource:graphql\nx-ratelimit-remaining:0\nx-ratelimit-reset:10060\nretry-after:1\n";
    let permission = br#"{"message":"Resource not accessible by integration"}"#;
    assert_eq!(
        fixture.send(7, attempt.token, 403, exhausted, permission, 0),
        OK
    );
    let (denied, _) = fixture.next().unwrap();
    assert_eq!((denied.tag, denied.token, denied.code), (3, 1, 7));
    assert!(fixture.next().is_none());
    assert_eq!(fixture.state().wake_ms, 0);
    assert_eq!(fixture.state().attempts, 1);
    assert_eq!(fixture.send(11, 2, 0, &[], &listing, 1), OK);
    let (next, new_request) = fixture.next().unwrap();
    assert_eq!(next.tag, 1);
    assert_eq!(request, new_request);
    assert_eq!(fixture.state().attempts, 2);
}

#[test]
fn http_rate_markers_and_explicit_429_take_priority_over_permission() {
    let headers = b"x-ratelimit-remaining:0\n";
    let classify = |status, data: &[u8]| {
        http::response(status, ReadKind::GraphQl, headers, data, 0, 0)
            .unwrap()
            .rate_limit
            .map(|limit| limit.kind)
    };
    assert_eq!(
        classify(
            403,
            br#"{"message":"Forbidden","error_description":"RATE LIMIT EXCEEDED"}"#
        ),
        Some(LimitKind::Primary)
    );
    assert_eq!(
        classify(
            403,
            br#"{"message":"permission","errors":[{"message":"Abuse detection"}]}"#
        ),
        Some(LimitKind::Secondary)
    );
    assert_eq!(
        classify(403, br#"{"message":"Forbidden","documentation_url":"https://example.invalid/rate limit exceeded"}"#),
        None
    );
    assert_eq!(classify(403, b"not on the allow list"), None);
    assert_eq!(
        classify(429, br#"{"message":"Forbidden"}"#),
        Some(LimitKind::Primary)
    );
}

impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe { gh_bridge_destroy(self.handle) };
    }
}

#[test]
fn detached_and_duplicate_completions_cannot_replace_the_representation() {
    let mut fixture = Fixture::new();
    let first = fixture.start(1);
    assert_eq!(
        fixture.send(7, first.token, 200, b"etag:one\n", b"original", 2),
        OK
    );
    assert_eq!(fixture.next().unwrap().1, b"original");
    assert_eq!(
        fixture.send(7, first.token, 200, b"etag:stale\n", b"wrong", 3),
        STALE
    );
    let retired = fixture.start(2);
    assert_eq!(fixture.send(2, 0, 0, &[], &[], 4), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 2);
    assert_eq!(fixture.next().unwrap().0.code, 1);
    assert_eq!(
        fixture.send(7, retired.token, 200, b"etag:stale\n", b"wrong", 5),
        STALE
    );
    let old = fixture.scope;
    fixture.scope.lease.low += 1;
    assert_eq!(fixture.send(1, 0, 54321, &[], &[], 6), OK);
    assert_eq!(fixture.send_scoped(old, 3, 0, 0, &[], &[], 6), STALE);
    assert_eq!(
        fixture.send_scoped(old, 7, retired.token, 304, &[], &[], 6),
        STALE
    );
    assert_eq!(fixture.send(5, 3, 0, &[], &[], 6), OK);
    let (fresh, bytes) = fixture.next().unwrap();
    assert_eq!(fresh.code, 1);
    assert_eq!(bytes, b"/userone");
    assert_eq!(fixture.send(7, fresh.token, 304, &[], &[], 7), OK);
    assert_eq!(fixture.next().unwrap().1, b"original");
    assert_eq!(fixture.state().terminal, 3);
}

#[test]
fn saturated_subscribers_have_terminal_capacity_and_cancel_only_the_last_effect() {
    let fixture = Fixture::new();
    let attempt = fixture.start(1);
    for token in 2..=MAX_PENDING as u64 {
        assert_eq!(fixture.send(5, token, 0, &[], &[], 0), OK);
        assert!(fixture.next().is_none());
    }
    assert_eq!(fixture.send(5, 17, 0, &[], &[], 0), FULL);
    assert_eq!(fixture.send(6, 1, 0, &[], &[], 0), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 3);
    assert!(fixture.next().is_none());
    assert_eq!(fixture.send(9, 0, 0, &[], &[], 1), OK);
    let cancel = fixture.next().unwrap().0;
    assert_eq!((cancel.tag, cancel.token), (2, attempt.token));
    let mut completed: Vec<_> = (1..MAX_PENDING)
        .map(|_| fixture.next().unwrap().0.token)
        .collect();
    completed.sort_unstable();
    assert_eq!(completed, (2..=MAX_PENDING as u64).collect::<Vec<_>>());
    assert!(fixture.next().is_none());
    let state = fixture.state();
    assert_eq!((state.entered, state.attempts, state.terminal), (16, 1, 16));
}

#[test]
fn bounded_raw_ingress_and_buffer_retry_leave_pending_work_intact() {
    let fixture = Fixture::new();
    let attempt = fixture.start(1);
    assert_eq!(
        fixture.send(7, attempt.token, 200, &[], &vec![0; MAX_BODY + 1], 0),
        INVALID
    );
    assert_eq!(
        fixture.send(7, attempt.token, 200, b"not-a-header", &[], 0),
        INVALID
    );
    assert_eq!(
        fixture.send(7, attempt.token, 200, b"etag:tag\n", &vec![42; MAX_BODY], 0),
        OK
    );
    let (result, payload) = fixture.next().unwrap();
    assert_eq!(result.token, 1);
    assert_eq!(payload, vec![42; MAX_BODY]);
}

#[test]
fn rust_controls_retry_and_signed_out_retirement() {
    let fixture = Fixture::new();
    let first = fixture.start(1);
    assert_eq!(
        fixture.send(7, first.token, 429, b"retry-after:1\n", &[], 0),
        OK
    );
    assert!(fixture.next().is_none());
    assert_eq!(fixture.state().wake_ms, 1000);
    assert_eq!(fixture.send(8, 0, 0, &[], &[], 999), OK);
    assert!(fixture.next().is_none());
    assert_eq!(fixture.send(8, 0, 0, &[], &[], 1000), OK);
    let retry = fixture.next().unwrap().0;
    assert_ne!(first.token, retry.token);
    assert_eq!(fixture.send(7, retry.token, 401, &[], &[], 1000), OK);
    assert_eq!(fixture.next().unwrap().0.code, 3);
    assert_eq!(fixture.send(5, 2, 0, &[], &[], 1000), STALE);
    assert_eq!(fixture.send(1, 0, 54321, &[], &[], 1000), STALE);
}

#[test]
fn unwind_is_fenced_and_poisoned_runtime_never_drains() {
    let fixture = Fixture::new();
    let _ = fixture.start(1);
    assert_eq!(fixture.send(10, 0, 0, &[], &[], 0), FATAL);
    let mut event = Event::default();
    assert_eq!(
        unsafe { gh_bridge_next(fixture.handle, &mut event, std::ptr::null_mut(), 0) },
        FATAL
    );
    assert_eq!(fixture.send(6, 1, 0, &[], &[], 0), FATAL);
}

#[test]
fn viewer_files_uses_retained_reference_and_cancelled_revision_cannot_publish_staged_patch() {
    use gh_rust_github_core::dashboard::DashboardCategory;

    let fixture = Fixture::with_mode(1);
    let send = |tag, token, code, body: &[u8]| fixture.send(tag, token, code, &[], body, 0);
    let prefix = [
        1u128.to_be_bytes().as_slice(),
        1u64.to_be_bytes().as_slice(),
    ]
    .concat();
    let mut catalog_input = prefix.clone();
    catalog_input.push(0);
    assert_eq!(send(14, 1, 1, &catalog_input), STALE);
    assert_eq!(send(11, 1, 0, &dashboard_listing("fixture/project")), OK);
    let (listing, _) = fixture.next().unwrap();
    let response = br#"{"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{"__typename":"PullRequest","repository":{"nameWithOwner":"fixture/project"},"number":1,"title":"Fixture","url":"https://github.com/fixture/project/pull/1","isDraft":false,"updatedAt":"2026-10-10T00:00:00Z","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}}}"#;
    assert_eq!(send(7, listing.token, 200, response), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);

    let bridge = unsafe { &*fixture.handle };
    let reference = bridge
        .dashboard
        .last_good(DashboardCategory::Observed)
        .unwrap()
        .rows[0]
        .reference
        .clone()
        .unwrap();
    let append = |output: &mut Vec<u8>, value: &str| {
        output.extend((value.len() as u16).to_be_bytes());
        output.extend(value.as_bytes());
    };
    let mut bind = prefix.clone();
    bind.extend(reference.incarnation.to_be_bytes());
    bind.extend(reference.generation.account.0.to_be_bytes());
    bind.extend(&prefix);
    bind.push(2);
    bind.extend(reference.id.to_be_bytes());
    append(&mut bind, "fixture");
    append(&mut bind, "project");
    bind.extend(1i64.to_be_bytes());
    append(&mut bind, &reference.head);
    assert_eq!(send(14, 2, 0, &bind), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);

    assert_eq!(send(14, 3, 1, &catalog_input), OK);
    let (catalog, request) = fixture.next().unwrap();
    assert_eq!(catalog.code, 3);
    assert_eq!(&request[..catalog.value as usize], b"/graphql");
    assert_eq!(
        &request[catalog.value as usize..],
        include_bytes!(
            "../../../Packages/RustGitHubCore/tests/fixtures/viewer/catalog-first.request.json"
        )
    );
    let files = br#"{"data":{"repository":{"pullRequest":{"id":"fixture-pr","baseRefOid":"fixture-base","headRefOid":"fixture-head","changedFiles":1,"files":{"nodes":[],"pageInfo":{"hasNextPage":false}}}}}}"#;
    assert_eq!(send(7, catalog.token, 200, files), OK);
    assert_eq!(fixture.next().unwrap().1, files);
    let mut patch_input = prefix.clone();
    patch_input.push(1);
    for value in ["fixture-pr", "fixture-base", "fixture-head"] {
        append(&mut patch_input, value);
    }
    assert_eq!(send(14, 4, 2, &patch_input), OK);
    let (patch, target) = fixture.next().unwrap();
    assert_eq!(
        target,
        b"/repos/fixture/project/pulls/1/files?per_page=100&page=1"
    );
    assert_eq!(
        send(
            7,
            patch.token,
            200,
            br#"[{"filename":"File1.swift","sha":"blob"}]"#
        ),
        OK
    );
    let (revision, query) = fixture.next().unwrap();
    assert_eq!((revision.tag, revision.code), (1, 3));
    assert_eq!(
        &query[revision.value as usize..],
        include_bytes!(
            "../../../Packages/RustGitHubCore/tests/fixtures/viewer/revision.request.json"
        )
    );
    assert!(fixture.next().is_none());

    assert_eq!(send(14, 0, 3, &[]), OK);
    assert_eq!(fixture.next().unwrap().0.tag, 2);
    let (cancelled, bytes) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 4, 1));
    assert!(bytes.is_empty());
    assert_eq!(send(7, revision.token, 200, b"stale revision"), STALE);
    assert_eq!(send(14, 5, 2, &patch_input), STALE);
    assert!(fixture.next().is_none());
    assert_eq!(
        (
            fixture.state().entered,
            fixture.state().attempts,
            fixture.state().terminal
        ),
        (4, 4, 4)
    );
}

fn fixture_reference(fixture: &Fixture) -> Vec<u8> {
    use gh_rust_github_core::dashboard::DashboardCategory;

    let listing = dashboard_listing("fixture/project");
    let send = |tag, token, code, body: &[u8]| {
        settings_command(fixture, fixture.scope, tag, token, code, body)
    };
    assert_eq!(send(11, 1, 0, &listing), OK);
    let (attempt, _) = fixture.next().unwrap();
    let body = br#"{"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{"__typename":"PullRequest","repository":{"nameWithOwner":"fixture/project"},"number":1,"title":"Fixture","url":"https://github.com/fixture/project/pull/1","isDraft":false,"updatedAt":"2026-10-10T00:00:00Z","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}}}"#;
    assert_eq!(send(7, attempt.token, 200, body), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);
    let bridge = unsafe { &*fixture.handle };
    let row = &bridge
        .dashboard
        .last_good(DashboardCategory::Observed)
        .unwrap()
        .rows[0];
    let reference = row.reference.as_ref().unwrap();
    let mut bytes = listing[..24].to_vec();
    bytes.extend(reference.incarnation.to_be_bytes());
    bytes.extend(reference.generation.account.0.to_be_bytes());
    bytes.extend(&listing[..24]);
    bytes.push(2);
    bytes.extend(reference.id.to_be_bytes());
    dashboard::text(&mut bytes, "fixture").unwrap();
    dashboard::text(&mut bytes, "project").unwrap();
    bytes.extend(1i64.to_be_bytes());
    dashboard::text(&mut bytes, &reference.head).unwrap();
    bytes
}

fn actions_reference(fixture: &Fixture) -> Vec<u8> {
    let mut bytes = fixture_reference(fixture);
    bytes.extend(99i64.to_be_bytes());
    bytes
}

#[test]
fn conversation_mode_sends_lifecycle_cancellation_to_the_superseded_token() {
    let dashboard = Fixture::with_mode(1);
    let scope = dashboard.scope;
    let generation = &dashboard_listing("fixture/project")[..24];
    assert_eq!(
        settings_command(&dashboard, scope, 14, 2, 10, generation),
        INVALID
    );
    assert_eq!(
        settings_command(&dashboard, scope, 1, 5, 54321, &[]),
        INVALID
    );
    assert!(dashboard.next().is_none());
    assert_eq!(dashboard.state().attempts, 0);

    let handle = gh_bridge_create(
        2,
        size_of::<Command>() as u32,
        size_of::<Event>() as u32,
        scope.runtime,
    );
    assert!(!handle.is_null());
    let fixture = Fixture { handle, scope };
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(fixture.send(1, 5, 54321, &[], &[], 0), INVALID);
    assert_eq!(send(1, 5 | logs::INSTALL_FLAG, 54321, &[]), INVALID);
    assert_eq!(send(1, 5, 54321, &[]), OK);
    assert_eq!(send(14, 2, 10, generation), STALE);
    assert_eq!(send(14, 2, 1, generation), INVALID);
    assert_eq!(send(14, 2, 11, generation), INVALID);
    assert_eq!(send(14, 2, 12, generation), INVALID);
    assert!(fixture.next().is_none());
    let reference = fixture_reference(&fixture);
    assert_eq!(send(14, 2, 0, &reference), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);

    assert_eq!(send(14, 3, 10, generation), OK);
    let (held, request) = fixture.next().unwrap();
    assert_eq!((held.tag, held.code), (1, 3));
    assert_eq!(&request[..held.value as usize], b"/graphql");
    assert_eq!(
        &request[held.value as usize..],
        include_bytes!(
            "../../../Packages/RustGitHubCore/tests/fixtures/viewer/lifecycle.request.json"
        )
    );
    assert_eq!(send(14, 4, 10, generation), OK);
    let mut replacement = None;
    let mut cancelled = None;
    let mut aborted = None;
    while let Some((event, _)) = fixture.next() {
        match event.tag {
            1 => replacement = Some(event.token),
            2 => aborted = Some(event.token),
            3 => cancelled = Some((event.token, event.code)),
            _ => panic!("unexpected Conversation event"),
        }
    }
    assert_eq!(aborted, Some(held.token));
    assert_eq!(cancelled, Some((3, 1)));
    let replacement = replacement.unwrap();
    assert_eq!(send(7, held.token, 200, b"stale response"), STALE);
    let partial = br#"{"data":{"repository":{"pullRequest":{"id":"PR_fixture","state":"OPEN","isDraft":true}}},"errors":[{"message":"Synthetic denied lifecycle field"}]}"#;
    assert_eq!(send(7, replacement, 200, partial), OK);
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 4, 15));
    assert!(bytes.is_empty() && fixture.next().is_none());
    assert_eq!(
        (
            fixture.state().entered,
            fixture.state().attempts,
            fixture.state().terminal
        ),
        (4, 3, 4)
    );
}

#[test]
fn fresh_viewer_requires_its_install_flag_and_denies_patch_commands() {
    let dashboard = Fixture::with_mode(1);
    let scope = dashboard.scope;
    let handle = gh_bridge_create(
        2,
        size_of::<Command>() as u32,
        size_of::<Event>() as u32,
        scope.runtime,
    );
    assert!(!handle.is_null());
    let fixture = Fixture { handle, scope };
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    let flag = viewer::FRESH_READS_INSTALL_FLAG;
    assert_eq!(send(1, 1 | flag, 54321, &[]), INVALID);
    assert_eq!(send(1, 6 | flag, 54321, &[]), INVALID);
    assert_eq!(send(1, 5 | flag, 54321, &[]), OK);
    assert_eq!(send(1, 5, 54321, &[]), INVALID);

    let reference = fixture_reference(&fixture);
    let listing_attempts = fixture.state().attempts;
    assert_eq!(send(14, 2, 0, &reference), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);
    let mut catalog = reference[..24].to_vec();
    catalog.push(0);
    let revision = ["PR_fixture", "fixture-base", "fixture-head"];
    let mut patch = reference[..24].to_vec();
    patch.push(1);
    for value in revision {
        dashboard::text(&mut patch, value).unwrap();
    }
    assert_eq!(send(14, 3, 2, &patch), INVALID);

    let mut viewed = reference[..24].to_vec();
    dashboard::text(&mut viewed, "File1.swift").unwrap();
    viewed.push(0);
    for value in revision {
        dashboard::text(&mut viewed, value).unwrap();
    }
    let mut comment = reference[..24].to_vec();
    comment.push(0);
    dashboard::text(&mut comment, "IC_fixture_1").unwrap();
    dashboard::text(&mut comment, "PR_fixture").unwrap();
    for (token, code, bytes) in [(3, 11, viewed), (4, 12, comment)] {
        assert_eq!(send(14, token, code, &bytes), OK);
        let (terminal, bytes) = fixture.next().unwrap();
        assert_eq!(
            (terminal.tag, terminal.token, terminal.code),
            (3, token, 10)
        );
        assert!(bytes.is_empty());
    }
    assert!(fixture.next().is_none());
    assert_eq!(fixture.state().attempts, listing_attempts);

    assert_eq!(send(14, 5, 1, &catalog), OK);
    let (attempt, request) = fixture.next().unwrap();
    assert_eq!((attempt.tag, attempt.code), (LARGE_START, 3));
    assert_eq!(&request[..attempt.value as usize], b"/graphql");
    assert_eq!(
        &request[attempt.value as usize..],
        include_bytes!(
            "../../../Packages/RustGitHubCore/tests/fixtures/viewer/catalog-first.request.json"
        )
    );
}

#[test]
fn actions_tag_requires_the_exclusive_mode_and_a_live_dashboard_occurrence() {
    let dashboard = Fixture::with_mode(1);
    let valid = actions_reference(&dashboard);
    assert_eq!(
        settings_command(&dashboard, dashboard.scope, 15, 2, 0, &valid),
        INVALID
    );
    assert_eq!(
        settings_command(&dashboard, dashboard.scope, 1, 3, 54321, &[]),
        INVALID
    );
    assert!(dashboard.next().is_none());
    assert_eq!(dashboard.state().entered, 1);

    let scope = dashboard.scope;
    let handle = gh_bridge_create(
        2,
        size_of::<Command>() as u32,
        size_of::<Event>() as u32,
        scope.runtime,
    );
    assert!(!handle.is_null());
    let fixture = Fixture { handle, scope };
    assert_eq!(fixture.send(1, 3, 54321, &[], &[], 0), INVALID);
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(send(1, 3, 54321, &[]), OK);
    let input = actions_reference(&fixture);
    assert_eq!(send(14, 2, 0, &input), INVALID);
    assert_eq!(send(15, 2, 0, &input[..input.len() - 1]), INVALID);
    assert_eq!(send(15, 2, 0, &input), OK);
    let (attempt, target) = fixture.next().unwrap();
    assert_eq!((attempt.tag, attempt.code), (1, 0));
    assert_eq!(&target, b"/repos/fixture/project/actions/runs/99");
    assert_eq!(send(6, 2, 0, &[]), OK);
    let (abort, _) = fixture.next().unwrap();
    assert_eq!((abort.tag, abort.token), (2, attempt.token));
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 2, 1));
    assert_eq!(send(7, attempt.token, 200, b"{}"), STALE);
    assert!(fixture.next().is_none());
    assert_eq!(
        (
            fixture.state().entered,
            fixture.state().attempts,
            fixture.state().terminal
        ),
        (2, 2, 2)
    );
}

#[test]
fn viewer_actions_mode_rejects_an_unbound_checks_occurrence_without_http() {
    let dashboard = Fixture::with_mode(1);
    let generation = [
        1u128.to_be_bytes().as_slice(),
        1u64.to_be_bytes().as_slice(),
    ]
    .concat();
    let mut checks = generation.clone();
    checks.push(0);
    assert_eq!(dashboard.send(14, 1, 4, &[], &checks, 0), INVALID);
    assert!(dashboard.next().is_none());

    let scope = dashboard.scope;
    let handle = gh_bridge_create(
        2,
        size_of::<Command>() as u32,
        size_of::<Event>() as u32,
        scope.runtime,
    );
    assert!(!handle.is_null());
    let fixture = Fixture { handle, scope };
    assert_eq!(fixture.send(1, 4, 54321, &[], &[], 0), INVALID);
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(send(1, 4, 54321, &[]), OK);
    assert_eq!(send(14, 1, 1, &checks), INVALID);
    assert_eq!(send(14, 1, 4, &checks), STALE);
    assert!(fixture.next().is_none());

    let mut origin = generation.clone();
    origin.extend(scope.runtime.number().to_be_bytes());
    origin.extend(scope.account.number().to_be_bytes());
    origin.extend(generation);
    origin.extend(17u128.to_be_bytes());
    dashboard::text(&mut origin, "fixture").unwrap();
    dashboard::text(&mut origin, "project").unwrap();
    origin.extend(1i64.to_be_bytes());
    dashboard::text(&mut origin, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
    origin.push(0);
    origin.extend(99i64.to_be_bytes());
    assert_eq!(send(15, 2, 0, &origin), OK);
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 2, 10));
    assert!(bytes.is_empty() && fixture.next().is_none());
    assert_eq!(fixture.state().attempts, 0);
}

#[test]
fn actions_log_gate_requires_opt_in_and_the_original_scoped_selection() {
    fn fixture() -> Fixture {
        let id = |low| Id { high: 0, low };
        let scope = Scope {
            runtime: id(1),
            account: id(2),
            lease: id(3),
        };
        let handle = gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        );
        assert!(!handle.is_null());
        Fixture { handle, scope }
    }

    let denied = fixture();
    let deny = |tag, token, code, body: &[u8]| {
        settings_command(&denied, denied.scope, tag, token, code, body)
    };
    assert_eq!(deny(1, logs::INSTALL_FLAG | 1, 54321, &[]), INVALID);
    assert_eq!(deny(1, 3, 54321, &[]), OK);
    assert_eq!(deny(1, logs::INSTALL_FLAG | 3, 54321, &[]), INVALID);
    assert_eq!(deny(logs::SUBMIT, 1, 0, &[0; 32]), INVALID);
    assert_eq!(deny(logs::COMPLETE, 1, 0, &[]), INVALID);
    assert!(denied.next().is_none());

    let bridge = fixture();
    let scope = bridge.scope;
    let send =
        |tag, token, code, body: &[u8]| settings_command(&bridge, scope, tag, token, code, body);
    assert_eq!(send(1, logs::INSTALL_FLAG | 3, 54321, &[]), OK);
    let mut reference = actions_reference(&bridge);
    reference.truncate(reference.len() - 8);
    reference.extend(50i64.to_be_bytes());
    assert_eq!(send(15, 2, 1, &reference), OK);
    let (job, _) = bridge.next().unwrap();
    assert_eq!(send(7, job.token, 200, br#"{"id":50,"run_id":99,"run_attempt":2,"head_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","status":"completed","conclusion":"failure"}"#), OK);
    let (run, _) = bridge.next().unwrap();
    assert_eq!(send(7, run.token, 200, br#"{"id":99,"run_attempt":4,"head_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","status":"completed","conclusion":"failure","created_at":"2026-10-10T00:00:00.123Z"}"#), OK);
    let (permission, _) = bridge.next().unwrap();
    assert_eq!(send(7, permission.token, 200, br#"{"data":{"repository":{"pullRequest":{"headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","repository":{"viewerPermission":"READ"}}}}}"#), OK);
    let (details, _) = bridge.next().unwrap();
    assert_eq!((details.tag, details.code, details.value), (3, 0, 2));
    assert!(bridge.next().is_none());
    assert_eq!(bridge.state().attempts, 4);

    let mut ticket = reference[..24].to_vec();
    ticket.extend(details.value.to_be_bytes());
    let mut forged = ticket.clone();
    forged[0] ^= 0xff;
    assert_eq!(send(logs::SUBMIT, 3, 0, &forged), OK);
    assert_eq!(bridge.next().unwrap().0.code, 10);
    assert_eq!(send(logs::SUBMIT, 4, 0, &ticket), OK);
    let (api, target) = bridge.next().unwrap();
    assert_eq!((api.tag, api.code, api.value), (logs::START, 0, 0));
    assert_eq!(&target, b"/repos/fixture/project/actions/jobs/50/logs");

    let location = "https://results-receiver.actions.githubusercontent.com/rust-log/plain?sig=fixture%2Bexact%3D";
    let mut headers = vec![0, 1];
    dashboard::text(&mut headers, location).unwrap();
    headers.push(0);
    assert_eq!(
        settings_command_with_headers(
            &bridge,
            scope,
            logs::COMPLETE,
            api.token,
            302,
            &headers,
            b"unexpected body"
        ),
        INVALID
    );
    assert_eq!(
        settings_command_with_headers(
            &bridge,
            scope,
            logs::COMPLETE,
            api.token,
            302,
            &headers,
            &[]
        ),
        OK
    );
    let (storage, target) = bridge.next().unwrap();
    assert_eq!(
        (storage.tag, storage.code, storage.value),
        (logs::START, 1, 65_536)
    );
    assert_eq!(target, location.as_bytes());
    assert_eq!(send(logs::COMPLETE, api.token, 0, &[]), STALE);
    assert_eq!(
        settings_command_with_headers(
            &bridge,
            scope,
            logs::COMPLETE,
            storage.token,
            200,
            &[0, 0, 0],
            b"job preview\n"
        ),
        OK
    );
    let (end, preview) = bridge.next().unwrap();
    assert_eq!((end.tag, end.token, end.code), (3, 4, 0));
    assert_eq!(&preview, b"\x00job preview\n");

    assert_eq!(send(logs::SUBMIT, 5, 0, &ticket), OK);
    let (held, _) = bridge.next().unwrap();
    assert_eq!(send(logs::SUBMIT, 0, 1, &[]), OK);
    let (abort, _) = bridge.next().unwrap();
    assert_eq!((abort.tag, abort.token), (2, held.token));
    let (cancelled, _) = bridge.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 5, 1));
    assert_eq!(
        settings_command_with_headers(
            &bridge,
            scope,
            logs::COMPLETE,
            held.token,
            302,
            &headers,
            &[]
        ),
        STALE
    );
    assert_eq!(send(logs::SUBMIT, 6, 0, &ticket), OK);
    assert_eq!(bridge.next().unwrap().0.code, 10);
    assert!(bridge.next().is_none());
    assert_eq!(bridge.state().attempts, 7);
}

#[test]
fn dashboard_details_requires_opt_in_and_resolves_the_issued_reference_locally() {
    use gh_rust_github_core::dashboard::DashboardCategory;

    fn fixture() -> Fixture {
        let id = |low| Id { high: 0, low };
        let scope = Scope {
            runtime: id(1),
            account: id(2),
            lease: id(3),
        };
        let handle = gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        );
        assert!(!handle.is_null());
        Fixture { handle, scope }
    }

    let legacy = fixture();
    let send = |tag, token, code, body: &[u8]| {
        settings_command(&legacy, legacy.scope, tag, token, code, body)
    };
    assert_eq!(
        send(1, dashboard_details::INSTALL_FLAG | 4, 54321, &[]),
        INVALID
    );
    assert_eq!(send(1, 3, 54321, &[]), OK);
    assert_eq!(
        send(1, dashboard_details::INSTALL_FLAG | 3, 54321, &[]),
        INVALID
    );
    assert_eq!(send(dashboard_details::SUBMIT, 1, 1, &[0; 32]), INVALID);
    assert!(legacy.next().is_none());

    let fixture = fixture();
    let send = |tag, token, code, body: &[u8]| {
        settings_command(&fixture, fixture.scope, tag, token, code, body)
    };
    assert_eq!(send(1, dashboard_details::INSTALL_FLAG | 3, 54321, &[]), OK);
    let listing = dashboard_listing("elsewhere/library");
    assert_eq!(send(11, 1, 0, &listing), OK);
    let (page, _) = fixture.next().unwrap();
    let body = br#"{"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{"__typename":"PullRequest","repository":{"nameWithOwner":"elsewhere/library"},"number":2,"title":"Fixture","url":"https://github.com/elsewhere/library/pull/2","isDraft":false,"updatedAt":"2026-10-10T00:00:00Z","headRefOid":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}]}}}"#;
    assert_eq!(send(7, page.token, 200, body), OK);
    assert_eq!(fixture.next().unwrap().0.code, 0);
    assert!(fixture.next().is_none());

    let bridge = unsafe { &*fixture.handle };
    let row = &bridge
        .dashboard
        .last_good(DashboardCategory::Observed)
        .unwrap()
        .rows[0];
    let reference = row.reference.as_ref().unwrap();
    let mut bytes = listing[..24].to_vec();
    bytes.extend(reference.incarnation.to_be_bytes());
    bytes.extend(reference.generation.account.0.to_be_bytes());
    bytes.extend(&listing[..24]);
    bytes.push(2);
    let occurrence = bytes.len();
    bytes.extend(reference.id.to_be_bytes());
    dashboard::text(&mut bytes, "elsewhere").unwrap();
    dashboard::text(&mut bytes, "library").unwrap();
    bytes.extend(2i64.to_be_bytes());
    dashboard::text(&mut bytes, &reference.head).unwrap();

    let mut comments = bytes.clone();
    comments.extend([8, 4]);
    let mut forged = comments.clone();
    forged[occurrence] ^= 0xff;
    assert_eq!(send(dashboard_details::SUBMIT, 2, 1, &forged), OK);
    let (rejected, _) = fixture.next().unwrap();
    assert_eq!((rejected.tag, rejected.token, rejected.code), (3, 2, 9));
    assert!(fixture.next().is_none());

    assert_eq!(send(dashboard_details::SUBMIT, 3, 1, &comments), OK);
    let (comment, request) = fixture.next().unwrap();
    assert_eq!((comment.tag, comment.code), (LARGE_START, 3));
    assert_eq!(&request[..comment.value as usize], b"/graphql");
    assert_eq!(
        &request[comment.value as usize..],
        include_bytes!(
            "../../../Packages/RustGitHubCore/tests/fixtures/dashboard_details/comments.json"
        )
    );
    assert_eq!(send(7, comment.token, 200, br#"{"data":{"repository":{"pullRequest":{"headRefOid":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","reviewThreads":{"nodes":[]}}}}}"#), OK);
    let (done, value) = fixture.next().unwrap();
    assert_eq!((done.tag, done.token, done.code), (3, 3, 0));
    assert_eq!(value, &[0; 8]);

    bytes.extend([4, 9]);
    assert_eq!(send(dashboard_details::SUBMIT, 4, 0, &bytes), OK);
    let (check, check_target) = fixture.next().unwrap();
    let (status, status_target) = fixture.next().unwrap();
    assert_eq!(&check_target, b"/repos/elsewhere/library/commits/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/check-runs?per_page=9");
    assert_eq!(&status_target, b"/repos/elsewhere/library/commits/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/status?per_page=9");
    assert!(fixture.next().is_none());
    assert_eq!(send(6, 4, 0, &[]), OK);
    for expected in [check.token, status.token] {
        let (abort, _) = fixture.next().unwrap();
        assert_eq!((abort.tag, abort.token), (2, expected));
    }
    let (cancelled, _) = fixture.next().unwrap();
    assert_eq!((cancelled.tag, cancelled.token, cancelled.code), (3, 4, 1));
    assert_eq!(send(7, check.token, 200, b"{}"), STALE);
    assert!(fixture.next().is_none());
    assert_eq!(fixture.state().attempts, 4);
}

#[test]
fn request_ids_are_short_hexadecimal_tokens() {
    let id = |value: &str| {
        http::request_id(format!("etag:\"1\"\nx-github-request-id:{value}\n").as_bytes())
            .map(|id| String::from_utf8(id.to_vec()).unwrap())
    };
    let valid = "C0DE:1A2B:3C4D5E:6F7A8B:65A1B2C3";
    assert_eq!(id(valid).as_deref(), Some(valid));
    for invalid in [
        "",
        "gho_token",
        "C0DE 1A2B",
        "octo-labs/workbench",
        &"A".repeat(65),
    ] {
        assert_eq!(id(invalid), None);
    }
    assert!(http::request_id(b"etag:\"1\"\n").is_none());
}

fn repository_page(prefix: &str, count: usize, padding: usize) -> Vec<u8> {
    let rows: Vec<_> = (0..count)
        .map(|index| {
            format!(
                r#"{{"full_name":"{prefix}{index:03}","description":"{}"}}"#,
                "x".repeat(padding)
            )
        })
        .collect();
    format!("[{}]", rows.join(",")).into_bytes()
}

#[test]
fn settings_discovery_reads_pages_larger_than_an_ordinary_body() {
    let fixture = settings_fixture();
    let send = |tag, token, code, body: &[u8]| {
        settings_command(&fixture, fixture.scope, tag, token, code, body)
    };
    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    for (page, count) in [("first/repo", 100), ("second/repo", 31)] {
        let body = repository_page(page, count, 12_000);
        assert!(body.len() > MAX_BODY);
        let (attempt, _) = fixture.next().unwrap();
        assert_eq!(attempt.tag, LARGE_START);
        assert_eq!(send(7, attempt.token, 200, &body), OK);
    }
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 1, 0));
    assert_eq!(bytes[..6], [1, 0, 0, 0, 0, 131]);
    assert!(bytes.windows(14).any(|name| name == b"second/repo030"));
}

#[test]
fn settings_responses_stay_bounded_and_recover_after_overflow() {
    let fixture = settings_fixture();
    let send = |tag, token, code, body: &[u8]| {
        settings_command(&fixture, fixture.scope, tag, token, code, body)
    };
    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    let (attempt, _) = fixture.next().unwrap();
    assert_eq!(
        send(7, attempt.token, 200, &vec![b' '; MAX_LARGE_BODY + 1]),
        INVALID
    );
    // The host reports a body that passes its limit as an overflow.
    assert_eq!(send(7, attempt.token, 1, &[]), OK);
    let (failure, _) = fixture.next().unwrap();
    assert_eq!((failure.tag, failure.token, failure.code), (3, 1, 4));

    assert_eq!(send(13, 2, 0, &[1, 0]), OK);
    let (attempt, _) = fixture.next().unwrap();
    let mut body = br#"[{"full_name":"a/b"}]"#.to_vec();
    body.resize(MAX_LARGE_BODY, b' ');
    assert_eq!(send(7, attempt.token, 200, &body), OK);
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 2, 0));
    assert_eq!(bytes, b"\x01\x00\x00\x00\x00\x01\x00\x03a/b");
}

#[test]
fn the_settings_allowance_does_not_reach_other_reads_on_the_lease() {
    let id = |low| Id { high: 0, low };
    let scope = Scope {
        runtime: id(1),
        account: id(2),
        lease: id(3),
    };
    let fixture = Fixture {
        handle: gh_bridge_create(
            2,
            size_of::<Command>() as u32,
            size_of::<Event>() as u32,
            scope.runtime,
        ),
        scope,
    };
    let send =
        |tag, token, code, body: &[u8]| settings_command(&fixture, scope, tag, token, code, body);
    assert_eq!(send(1, 7, 54321, &[]), OK);
    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    assert_eq!(fixture.next().unwrap().0.tag, LARGE_START);
    assert_eq!(send(5, 2, 0, &[]), OK);
    let (user, _) = fixture.next().unwrap();
    assert_eq!(user.tag, 1);
    assert_eq!(send(7, user.token, 200, &vec![42; MAX_BODY + 1]), INVALID);
    assert_eq!(send(7, user.token, 200, &vec![42; MAX_BODY]), OK);
    assert_eq!(fixture.next().unwrap().1, vec![42; MAX_BODY]);
    // Command input keeps the ordinary bound as well.
    assert_eq!(send(13, 3, 0, &vec![1; MAX_BODY + 1]), INVALID);
}

#[test]
fn settings_returns_thousands_of_repositories_with_the_longest_names() {
    let fixture = settings_fixture();
    let send = |tag, token, code, body: &[u8]| {
        settings_command(&fixture, fixture.scope, tag, token, code, body)
    };
    assert_eq!(send(13, 1, 0, &[1, 0]), OK);
    let owner = "o".repeat(39);
    for page in 0..=50 {
        let (attempt, _) = fixture.next().unwrap();
        let prefix = format!("{owner}/{}{page:03}", "n".repeat(94));
        let count = if page == 50 { 0 } else { 100 };
        assert_eq!(
            send(7, attempt.token, 200, &repository_page(&prefix, count, 0)),
            OK
        );
    }
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.code), (3, 0));
    assert_eq!(bytes[2..6], 5_000_u32.to_be_bytes());
    assert_eq!(bytes.len(), 6 + 5_000 * (2 + 140));
}

#[test]
fn a_large_settings_graphql_reply_keeps_its_rate_limit() {
    let limited = format!(
        r#"{{"padding":"{}","errors":[{{"type":"RATE_LIMITED"}}]}}"#,
        "x".repeat(MAX_BODY)
    );
    let response = http::response(200, ReadKind::GraphQl, &[], limited.as_bytes(), 0, 0).unwrap();
    assert_eq!(response.rate_limit.unwrap().kind, LimitKind::Primary);
}

#[test]
fn a_repository_check_keeps_the_ordinary_limit_and_explains_a_denial() {
    let fixture = settings_fixture();
    let send = |tag, token, code, headers: &[u8], body: &[u8]| {
        settings_command_with_headers(&fixture, fixture.scope, tag, token, code, headers, body)
    };
    let check = |token| {
        assert_eq!(send(13, token, 0, &[], b"\x01\x06\x00\x09orbit/app"), OK);
        let (attempt, payload) = fixture.next().unwrap();
        assert_eq!(attempt.tag, 1);
        assert!(payload.starts_with(b"/repos/orbit/app"));
        attempt.token
    };
    let attempt = check(1);
    assert_eq!(
        send(7, attempt, 200, &[], &vec![b' '; MAX_BODY + 1]),
        INVALID
    );
    assert_eq!(
        send(7, attempt, 200, &[], br#"{"id":1,"full_name":"Orbit/App"}"#),
        OK
    );
    let (terminal, bytes) = fixture.next().unwrap();
    assert_eq!((terminal.tag, terminal.token, terminal.code), (3, 1, 0));
    assert_eq!(bytes, b"\x01\x04\x00\x00\x00\x01\x00\x09Orbit/App");

    let forbidden = br#"{"message":"Forbidden"}"#;
    let oauth =
        br#"{"message":"The `orbit` organization has enabled OAuth App access restrictions."}"#;
    let network = br#"{"message":"The `orbit` organization has an IP allow list enabled."}"#;
    let sso = b"x-github-sso:required; url=https://github.test/sso\n";
    for (index, (status, headers, body, code, value)) in [
        (403, &[][..], &oauth[..], 24, 1),
        (403, &sso[..], &forbidden[..], 24, 2),
        (403, &[][..], &network[..], 24, 3),
        // An earlier explanation does not carry over to an unexplained denial.
        (403, &[][..], &forbidden[..], 13, 403),
        (404, &[][..], &br#"{"message":"Not Found"}"#[..], 13, 404),
        (301, &[][..], &b"{}"[..], 13, 301),
    ]
    .into_iter()
    .enumerate()
    {
        let token = index as u64 + 2;
        let attempt = check(token);
        assert_eq!(send(7, attempt, status, headers, body), OK);
        let (terminal, _) = fixture.next().unwrap();
        assert_eq!(
            (terminal.token, terminal.code, terminal.value),
            (token, code, value)
        );
    }
    assert_eq!(send(13, 20, 0, &[], b"\x01\x06\x00\x08orbit/.."), OK);
    assert_eq!(fixture.next().unwrap().0.code, 12);
}
