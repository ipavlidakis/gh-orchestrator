use gh_rust_github_core::reads::{
    AttemptId, Clock, Completion, CredentialScope, LeaseId, LimitKind, Origin, Partition,
    RateLimit, ReadCoordinator, ReadError, ReadKind, ReadPolicy, ReadRequest, ReadScope, Response,
    SessionIdentity, Transport, Validator,
};
use gh_rust_github_core::settings_catalog::driver::{
    SettingsDriver, SettingsEndpoints, SettingsError, SettingsId, SettingsOperation,
    SettingsPlatform, SettingsResult, SettingsTerminal,
};
use gh_rust_github_core::settings_catalog::response::{FieldConversions, ResponseError};
use gh_rust_github_core::settings_catalog::{
    CatalogCollation, CatalogError, CatalogOperation, CatalogResult, Repository,
};
use gh_rust_github_core::settings_insights::{Dashboard, DateInterval, ResultCaps};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const RUN_QUERY: &str = "/api/v3/repos/Orbit/App/actions/workflows/42/runs?per_page=100&page=1&created=2026-04-14T12:00:00Z..2026-04-15T12:00:00Z";
const DISCOVERY: &str = "/api/v3/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=1";
const RUNS: &[u8] = include_bytes!("fixtures/settings/driver_runs.json");
const CHECKS: &[u8] = include_bytes!("fixtures/settings/driver_check_runs.json");
const WORKFLOWS: &[u8] = br#"{"workflows":[{"id":42,"name":" CI ","path":".github/ci.yml","state":"active","html_url":"actions/ci build.yml"}]}"#;
const REST_JOBS: &[u8] = br#"{"total_count":2,"jobs":[{"id":3,"name":"build","status":"completed","conclusion":"failure","started_at":"2026-04-15T12:00:00Z","completed_at":"2026-04-15T12:00:04Z"}]}"#;
const NO_RUNS: &[u8] = br#"{"total_count":0,"workflow_runs":[]}"#;
const BASE: u64 = 1_776_254_400;

fn instant(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn interval() -> DateInterval {
    DateInterval {
        start: instant(BASE - 86_400) + Duration::from_millis(250),
        end: instant(BASE) + Duration::from_millis(750),
    }
}

fn installation(session: u128, lease: u128) -> CredentialScope {
    CredentialScope {
        session: SessionIdentity(session),
        lease: LeaseId(lease),
    }
}

fn repo(name: &str) -> Repository {
    Repository::parse(name).unwrap()
}

#[derive(Default)]
struct FoundationFixture {
    field_conversions: Cell<usize>,
}

impl FieldConversions for FoundationFixture {
    fn date(&self, value: &str) -> Option<SystemTime> {
        self.field_conversions.set(self.field_conversions.get() + 1);
        match value {
            "2026-04-15T12:00:00Z" => Some(instant(BASE)),
            "2026-04-15T12:00:02Z" => Some(instant(BASE + 2)),
            "2026-04-15T12:00:04Z" => Some(instant(BASE + 4)),
            _ => None,
        }
    }

    fn url(&self, value: &str) -> Option<String> {
        self.field_conversions.set(self.field_conversions.get() + 1);
        (value == "actions/ci build.yml").then(|| "actions/ci%20build.yml".into())
    }
}

impl CatalogCollation for FoundationFixture {
    fn repositories(&self, left: &str, right: &str) -> Ordering {
        // Fixed localized-standard ordering for the repository fixture.
        fn rank(name: &str) -> usize {
            ["Orbit/App", "orbit/tool2", "Orbit/Tool10"]
                .iter()
                .position(|candidate| *candidate == name)
                .unwrap()
        }
        rank(left).cmp(&rank(right))
    }

    fn display_names(&self, left: &str, right: &str) -> Ordering {
        self.name_key(left).cmp(&self.name_key(right))
    }

    fn name_key(&self, name: &str) -> String {
        name.to_ascii_lowercase()
    }
}

impl SettingsPlatform for FoundationFixture {
    fn day_start(&self, time: SystemTime) -> SystemTime {
        // Fixed for the synthetic records on this day, including jobs.
        assert!(time == instant(BASE + 2) || time == instant(BASE + 4));
        instant(BASE - 43_200)
    }

    fn equal_job_names(&self, left: &str, right: &str) -> bool {
        left.eq_ignore_ascii_case(right)
    }
}

#[derive(Clone, Default)]
struct TestClock(Rc<Cell<Duration>>);

impl Clock for TestClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

struct Attempt {
    id: AttemptId,
    scope: ReadScope,
    request: ReadRequest,
    validator: Option<Validator>,
}

#[derive(Default)]
struct Traffic {
    attempts: Vec<Attempt>,
    cancellations: Vec<AttemptId>,
}

#[derive(Clone, Default)]
struct OfflineTransport(Rc<RefCell<Traffic>>);

impl Transport for OfflineTransport {
    fn send(
        &mut self,
        id: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        self.0.borrow_mut().attempts.push(Attempt {
            id,
            scope,
            request: request.clone(),
            validator: validator.cloned(),
        });
    }

    fn cancel(&mut self, id: AttemptId) {
        self.0.borrow_mut().cancellations.push(id);
    }
}

struct Fixture {
    clock: TestClock,
    transport: OfflineTransport,
    reads: ReadCoordinator<TestClock, OfflineTransport>,
    driver: SettingsDriver,
    platform: FoundationFixture,
}

impl Fixture {
    fn new() -> Self {
        let clock = TestClock::default();
        let transport = OfflineTransport::default();
        let reads = ReadCoordinator::new(clock.clone(), transport.clone(), ReadPolicy::STANDARD);
        let driver = SettingsDriver::new(SettingsEndpoints {
            rest_origin: Origin::new("https", "fixture.example", None),
            rest_base_path: "/api/v3".into(),
            graphql_origin: Origin::new("https", "fixture.example", None),
            graphql_target: "/api/graphql".into(),
            maximum_response_bytes: 64 * 1024,
        });
        let mut fixture = Self {
            clock,
            transport,
            reads,
            driver,
            platform: FoundationFixture::default(),
        };
        assert!(fixture.install(installation(1, 1)).is_empty());
        fixture
    }

    fn install(&mut self, credentials: CredentialScope) -> Vec<SettingsTerminal> {
        self.reads.install_credentials(credentials).unwrap();
        self.driver.synchronize(&mut self.reads)
    }

    fn scope(&self) -> ReadScope {
        self.reads.scope(Partition::Authenticated).unwrap()
    }

    fn queue(&mut self, operation: SettingsOperation) -> SettingsId {
        self.driver.queue(self.scope(), operation).unwrap()
    }

    fn admit(&mut self, id: SettingsId) -> Option<SettingsTerminal> {
        self.driver.admit(&mut self.reads, id, &self.platform)
    }

    fn start(&mut self, operation: SettingsOperation) -> SettingsId {
        let id = self.queue(operation);
        assert_eq!(self.admit(id), None);
        id
    }

    fn wire(
        &self,
        index: usize,
        scope: ReadScope,
        method: &str,
        target: &str,
        operation: &str,
    ) -> AttemptId {
        let traffic = self.transport.0.borrow();
        let attempt = &traffic.attempts[index];
        assert_eq!(attempt.scope, scope);
        assert_eq!(attempt.request.origin.scheme(), "https");
        assert_eq!(attempt.request.origin.host(), "fixture.example");
        assert_eq!(attempt.request.kind.method(), method);
        assert_eq!(attempt.request.target, target);
        assert_eq!(attempt.request.operation, operation);
        assert_eq!(attempt.request.headers()["accept"], "application/json");
        assert_eq!(attempt.request.maximum_response_bytes(), Some(64 * 1024));
        assert_eq!(attempt.validator, None);
        if method == "GET" {
            assert_eq!(attempt.request.body, None);
            assert_eq!(attempt.request.headers().len(), 1);
        } else {
            assert_eq!(
                attempt.request.headers()["content-type"],
                "application/json"
            );
            assert_eq!(attempt.request.headers().len(), 2);
        }
        attempt.id
    }

    fn attempts(&self) -> usize {
        self.transport.0.borrow().attempts.len()
    }

    fn complete(&mut self, completion: &Completion) -> Option<SettingsTerminal> {
        self.driver
            .complete(&mut self.reads, completion, &self.platform)
    }

    fn reply(&mut self, attempt: AttemptId, bytes: &[u8]) -> Option<SettingsTerminal> {
        let completions = self.reads.complete(attempt, Ok(response(200, bytes, None)));
        let [completion] = completions.as_slice() else {
            panic!("expected one live subscriber")
        };
        self.complete(completion)
    }
}

fn response(status: u16, body: &[u8], rate_limit: Option<RateLimit>) -> Response {
    Response {
        status,
        body: body.to_vec(),
        cache: Default::default(),
        rate_limit,
    }
}

fn catalog(operation: CatalogOperation) -> SettingsOperation {
    SettingsOperation::Catalog(operation)
}

fn insights(job: Option<&str>) -> SettingsOperation {
    SettingsOperation::Insights {
        repository: repo("Orbit/App"),
        workflow_id: 42,
        job_name: job.map(str::to_owned),
        interval: interval(),
    }
}

fn terminal_result(
    terminal: SettingsTerminal,
    id: SettingsId,
    scope: ReadScope,
) -> Result<SettingsResult, SettingsError> {
    assert_eq!(terminal.id, id);
    assert_eq!(terminal.scope, scope);
    terminal.result
}

fn report(terminal: SettingsTerminal, id: SettingsId, scope: ReadScope) -> Dashboard {
    let SettingsResult::Insights(report) = terminal_result(terminal, id, scope).unwrap() else {
        panic!("expected Insights report")
    };
    report
}

#[test]
fn scoped_catalogs_observe_rest_requests_and_independent_terminal_order() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let discovery = fixture.start(catalog(CatalogOperation::CompatibilityRepositories {
        after: None,
    }));
    let workflows = fixture.start(catalog(CatalogOperation::Workflows(repo("Orbit/App"))));
    let job_names = fixture.start(catalog(CatalogOperation::JobNames {
        repository: repo("Orbit/App"),
        workflow_id: 42,
    }));
    let repos_wire = fixture.wire(0, scope, "GET", DISCOVERY, "listRepositories");
    let workflows_wire = fixture.wire(
        1,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/workflows",
        "listWorkflows",
    );
    let sample = fixture.wire(
        2,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/workflows/42/runs",
        "listWorkflowRuns",
    );

    assert!(
        fixture
            .reply(sample, br#"{"workflow_runs":[{"id":3}]}"#)
            .is_none()
    );
    let first = fixture.wire(
        3,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs",
        "listWorkflowRunJobs",
    );
    assert!(
        fixture
            .reply(
                first,
                br#"{"total_count":2,"jobs":[{"id":8,"name":" Build ","status":"queued"}]}"#
            )
            .is_none()
    );
    let second = fixture.wire(
        4,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs?page=2",
        "listWorkflowRunJobs",
    );
    assert_eq!(
        terminal_result(
            fixture
                .reply(
                    second,
                    br#"{"total_count":2,"jobs":[{"id":9,"name":"Test","status":"queued"}]}"#
                )
                .unwrap(),
            job_names,
            scope
        ),
        Ok(SettingsResult::Catalog(CatalogResult::JobNames(vec![
            "Build".into(),
            "Test".into()
        ])))
    );

    let terminal = fixture.reply(workflows_wire, WORKFLOWS).unwrap();
    let Ok(SettingsResult::Catalog(CatalogResult::Workflows(rows))) =
        terminal_result(terminal, workflows, scope)
    else {
        panic!("expected workflows")
    };
    assert_eq!(
        (
            rows[0].id,
            rows[0].name.as_str(),
            rows[0].html_url.as_deref()
        ),
        (42, "CI", Some("actions/ci%20build.yml"))
    );
    let terminal = fixture.reply(repos_wire, br#"[{"full_name":"Orbit/Tool10"},{"full_name":"orbit/tool2"},{"full_name":"Orbit/App"},{"full_name":"orbit/app"}]"#).unwrap();
    assert_eq!(
        terminal_result(terminal, discovery, scope),
        Ok(SettingsResult::Catalog(CatalogResult::Repositories(vec![
            repo("Orbit/App"),
            repo("orbit/tool2"),
            repo("Orbit/Tool10")
        ])))
    );
    assert_eq!(fixture.attempts(), 5);
}

#[test]
fn insights_observes_graphql_then_rest_and_reuses_jobs_only_for_equivalent_credentials() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let selection = fixture.start(insights(Some(" build ")));
    let runs = fixture.wire(0, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert!(fixture.reply(runs, RUNS).is_none());
    let checks = fixture.wire(1, scope, "POST", "/api/graphql", "batchWorkflowRunChecks");
    assert_eq!(
        fixture.transport.0.borrow().attempts[1]
            .request
            .body
            .as_deref(),
        Some(include_bytes!("fixtures/settings/check_run_post.json").as_slice())
    );
    assert_eq!(fixture.attempts(), 2);
    assert!(fixture.reply(checks, CHECKS).is_none());
    let jobs = fixture.wire(
        2,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs?per_page=100&page=1",
        "listWorkflowRunJobs",
    );
    let first = report(fixture.reply(jobs, REST_JOBS).unwrap(), selection, scope);
    assert_eq!(first.date_interval, interval());
    assert_eq!(first.summary.success_rate(), Some(0.5));
    assert_eq!(first.summary.failure_rate(), Some(0.5));
    assert_eq!(first.summary.average_duration_seconds, Some(3.0));
    assert_eq!(first.data_points[0].day_start, instant(BASE - 43_200));
    assert_eq!(
        first.result_caps,
        ResultCaps {
            workflow_runs: false,
            jobs: true
        }
    );

    let prior = installation(1, 1);
    assert!(fixture.reads.detach_credentials(prior).is_empty());
    assert!(fixture.driver.synchronize(&mut fixture.reads).is_empty());
    assert!(fixture.install(installation(1, 2)).is_empty());
    let equivalent = fixture.scope();
    let selection = fixture.start(insights(Some("BUILD")));
    let runs = fixture.wire(3, equivalent, "GET", RUN_QUERY, "listWorkflowRuns");
    assert_eq!(
        report(fixture.reply(runs, RUNS).unwrap(), selection, equivalent),
        first
    );
    assert_eq!(fixture.attempts(), 4);

    // Install a new identity while the first account is active and cached.
    // Settings must derive the identity paired with this new lease internally.
    let new_account = installation(2, 3);
    assert!(fixture.install(new_account).is_empty());
    let replacement = fixture.scope();
    let selection = fixture.start(insights(Some("build")));
    let runs = fixture.wire(4, replacement, "GET", RUN_QUERY, "listWorkflowRuns");
    assert!(fixture.reply(runs, RUNS).is_none());
    let checks = fixture.wire(
        5,
        replacement,
        "POST",
        "/api/graphql",
        "batchWorkflowRunChecks",
    );
    assert!(fixture.reply(checks, CHECKS).is_none());
    let jobs = fixture.wire(
        6,
        replacement,
        "GET",
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs?per_page=100&page=1",
        "listWorkflowRunJobs",
    );
    let terminal = fixture.reply(jobs, br#"{"jobs":[]}"#).unwrap();
    let fresh = report(terminal, selection, replacement);
    assert_eq!(fresh.summary.total_count(), 1);
    assert_eq!(fresh.summary.failure_count, 0);

    // Retirement after a detach drops the retained identity even though the
    // active scope is already absent. A fresh identity must fetch both sources.
    assert!(fixture.reads.detach_credentials(new_account).is_empty());
    assert!(fixture.driver.synchronize(&mut fixture.reads).is_empty());
    assert!(
        fixture
            .reads
            .retire_credentials(new_account.session)
            .is_empty()
    );
    assert!(fixture.driver.synchronize(&mut fixture.reads).is_empty());
    assert_eq!(
        fixture.driver.queue(replacement, insights(Some("build"))),
        Err(SettingsError::Unauthenticated)
    );
    assert_eq!(fixture.attempts(), 7);

    assert!(fixture.install(installation(3, 4)).is_empty());
    let fresh_scope = fixture.scope();
    fixture.start(insights(Some("build")));
    let runs = fixture.wire(7, fresh_scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert!(fixture.reply(runs, RUNS).is_none());
    let checks = fixture.wire(
        8,
        fresh_scope,
        "POST",
        "/api/graphql",
        "batchWorkflowRunChecks",
    );
    assert!(fixture.reply(checks, CHECKS).is_none());
    fixture.wire(
        9,
        fresh_scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs?per_page=100&page=1",
        "listWorkflowRunJobs",
    );
}

#[test]
fn canceled_and_retired_queued_work_has_zero_http_and_held_replies_never_decode() {
    let mut fixture = Fixture::new();
    let first = fixture.scope();
    let canceled = fixture.queue(catalog(CatalogOperation::Repositories));
    let terminal = fixture.driver.cancel(&mut fixture.reads, canceled).unwrap();
    assert_eq!(
        terminal_result(terminal, canceled, first),
        Err(SettingsError::Read(ReadError::Cancelled))
    );
    assert_eq!(fixture.admit(canceled), None);
    let replaced = fixture.queue(catalog(CatalogOperation::Repositories));
    let terminals = fixture.install(installation(2, 2));
    assert_eq!(terminals.len(), 1);
    assert_eq!(
        terminal_result(terminals.into_iter().next().unwrap(), replaced, first),
        Err(SettingsError::Read(ReadError::Cancelled))
    );
    assert_eq!(fixture.admit(replaced), None);
    assert_eq!(fixture.attempts(), 0);
    assert_eq!(
        fixture
            .driver
            .queue(first, catalog(CatalogOperation::Repositories)),
        Err(SettingsError::ScopeMismatch)
    );

    let second = fixture.scope();
    let loading = fixture.start(catalog(CatalogOperation::Workflows(repo("Orbit/App"))));
    let attempt = fixture.wire(
        0,
        second,
        "GET",
        "/api/v3/repos/Orbit/App/actions/workflows",
        "listWorkflows",
    );
    let replies = fixture
        .reads
        .complete(attempt, Ok(response(200, WORKFLOWS, None)));
    let [held] = replies.as_slice() else {
        panic!("expected one held reply")
    };
    let mismatched = Completion {
        subscription: held.subscription,
        scope: first,
        result: held.result.clone(),
    };
    assert_eq!(fixture.complete(&mismatched), None);
    assert_eq!(fixture.platform.field_conversions.get(), 0);

    // Coordinator credentials rotate before the feature receives the held reply.
    fixture
        .reads
        .install_credentials(installation(3, 3))
        .unwrap();
    let terminal = fixture.complete(held).unwrap();
    assert_eq!(
        terminal_result(terminal, loading, second),
        Err(SettingsError::Read(ReadError::Cancelled))
    );
    assert_eq!(fixture.complete(held), None);
    assert!(fixture.install(installation(3, 3)).is_empty());
    assert!(
        fixture
            .reads
            .complete(attempt, Ok(response(200, WORKFLOWS, None)))
            .is_empty()
    );
    assert_eq!(fixture.platform.field_conversions.get(), 0);
    assert_eq!(fixture.attempts(), 1);
}

#[test]
fn removing_a_repository_cancels_only_its_subscribers_and_leaves_shared_work_live() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let orbit = fixture.start(catalog(CatalogOperation::Workflows(repo("Orbit/App"))));
    let other = fixture.start(catalog(CatalogOperation::Workflows(repo("Orbit/Tool"))));
    let orbit_jobs = fixture.queue(insights(Some("build")));
    let discovery = fixture.start(catalog(CatalogOperation::Repositories));
    let shared = fixture.start(catalog(CatalogOperation::CompatibilityRepositories {
        after: None,
    }));
    assert_eq!(fixture.attempts(), 3);

    let orbit_wire = fixture.wire(
        0,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/workflows",
        "listWorkflows",
    );
    let other_wire = fixture.wire(
        1,
        scope,
        "GET",
        "/api/v3/repos/Orbit/Tool/actions/workflows",
        "listWorkflows",
    );
    let discovery_wire = fixture.wire(2, scope, "GET", DISCOVERY, "listRepositories");
    let terminals = fixture
        .driver
        .remove_repository(&mut fixture.reads, &repo("orbit/app"));
    assert_eq!(
        terminals
            .iter()
            .map(|terminal| terminal.id)
            .collect::<Vec<_>>(),
        [orbit, orbit_jobs]
    );
    for terminal in terminals {
        assert_eq!(terminal.scope, scope);
        assert_eq!(
            terminal.result,
            Err(SettingsError::Read(ReadError::Cancelled))
        );
    }
    assert_eq!(fixture.admit(orbit_jobs), None);
    let terminal = fixture
        .driver
        .cancel(&mut fixture.reads, discovery)
        .unwrap();
    assert_eq!(
        terminal_result(terminal, discovery, scope),
        Err(SettingsError::Read(ReadError::Cancelled))
    );
    assert_eq!(fixture.transport.0.borrow().cancellations, [orbit_wire]);
    assert!(
        fixture
            .reads
            .complete(orbit_wire, Ok(response(200, WORKFLOWS, None)))
            .is_empty()
    );
    assert_eq!(fixture.reply(other_wire, WORKFLOWS).unwrap().id, other);
    assert_eq!(fixture.reply(discovery_wire, b"[]").unwrap().id, shared);
    assert_eq!(fixture.attempts(), 3);
}

#[test]
fn graphql_throttle_waits_without_http_and_keeps_rest_and_terminal_scopes_exact() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let first = fixture.start(insights(Some("build")));
    let runs = fixture.wire(0, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert_eq!(fixture.reply(runs, RUNS), None);
    let graphql = fixture.wire(1, scope, "POST", "/api/graphql", "batchWorkflowRunChecks");
    let short = RateLimit {
        kind: LimitKind::Primary,
        status: 200,
        resource: Some("graphql".into()),
        retry_at: Duration::from_secs(2),
    };
    assert!(
        fixture
            .reads
            .complete(graphql, Ok(response(200, b"throttled", Some(short))))
            .is_empty()
    );
    assert_eq!(fixture.reads.next_retry_at(), Some(Duration::from_secs(2)));
    fixture.clock.0.set(Duration::from_secs(1));
    assert!(fixture.reads.wake_retries().is_empty());
    assert_eq!(fixture.attempts(), 2);

    let discovery = fixture.start(catalog(CatalogOperation::Repositories));
    let rest = fixture.wire(2, scope, "GET", DISCOVERY, "listRepositories");
    assert_eq!(fixture.reply(rest, b"[]").unwrap().id, discovery);
    fixture.clock.0.set(Duration::from_secs(2));
    assert!(fixture.reads.wake_retries().is_empty());
    let retry = fixture.wire(3, scope, "POST", "/api/graphql", "batchWorkflowRunChecks");
    assert_ne!(retry, graphql);
    let long = RateLimit {
        kind: LimitKind::Primary,
        status: 200,
        resource: Some("graphql".into()),
        retry_at: Duration::from_secs(60),
    };
    let completions = fixture
        .reads
        .complete(retry, Ok(response(200, CHECKS, Some(long.clone()))));
    let [completion] = completions.as_slice() else {
        panic!("expected one throttle terminal")
    };
    let terminal = fixture.complete(completion).unwrap();
    assert_eq!(
        terminal_result(terminal, first, scope),
        Err(SettingsError::Read(ReadError::RateLimited(long.clone())))
    );
    assert_eq!(fixture.complete(completion), None);

    let blocked = fixture.start(insights(Some("build")));
    let runs = fixture.wire(4, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    let terminal = fixture.reply(runs, RUNS).unwrap();
    assert_eq!(
        terminal_result(terminal, blocked, scope),
        Err(SettingsError::Read(ReadError::RateLimited(long)))
    );
    let traffic = fixture.transport.0.borrow();
    assert!(traffic.cancellations.is_empty());
    // Quota cost proxy: count actual wire attempts in each bucket.
    assert_eq!(
        traffic
            .attempts
            .iter()
            .map(|attempt| attempt.request.kind)
            .collect::<Vec<_>>(),
        [
            ReadKind::Rest,
            ReadKind::GraphQl,
            ReadKind::Rest,
            ReadKind::GraphQl,
            ReadKind::Rest
        ]
    );
}

#[test]
fn unavailable_empty_and_failed_paths_stop_at_the_last_eligible_request() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let cursor = fixture.queue(catalog(CatalogOperation::CompatibilityRepositories {
        after: Some("obsolete".into()),
    }));
    assert_eq!(
        terminal_result(fixture.admit(cursor).unwrap(), cursor, scope),
        Err(SettingsError::Catalog(CatalogError::Unavailable))
    );
    assert_eq!(fixture.attempts(), 0);
    let empty_catalog = fixture.start(catalog(CatalogOperation::JobNames {
        repository: repo("Orbit/App"),
        workflow_id: 42,
    }));
    let sample = fixture.wire(
        0,
        scope,
        "GET",
        "/api/v3/repos/Orbit/App/actions/workflows/42/runs",
        "listWorkflowRuns",
    );
    assert_eq!(
        terminal_result(
            fixture.reply(sample, NO_RUNS).unwrap(),
            empty_catalog,
            scope
        ),
        Ok(SettingsResult::Catalog(CatalogResult::JobNames(vec![])))
    );

    let empty = fixture.start(insights(Some("Build")));
    let runs = fixture.wire(1, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert_eq!(
        report(fixture.reply(runs, NO_RUNS).unwrap(), empty, scope)
            .summary
            .total_count(),
        0
    );
    let blank = fixture.start(insights(Some("  ")));
    let runs = fixture.wire(2, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert_eq!(
        report(fixture.reply(runs, RUNS).unwrap(), blank, scope)
            .summary
            .total_count(),
        3
    );
    let invalid = fixture.start(insights(Some("Build")));
    let runs = fixture.wire(3, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    assert_eq!(fixture.reply(runs, RUNS), None);
    let checks = fixture.wire(4, scope, "POST", "/api/graphql", "batchWorkflowRunChecks");
    let terminal = fixture
        .reply(
            checks,
            br#"{"errors":[{"message":"access denied"}],"data":null}"#,
        )
        .unwrap();
    assert_eq!(
        terminal_result(terminal, invalid, scope),
        Err(SettingsError::Response(ResponseError::Rejected(vec![
            "access denied".into()
        ])))
    );
    assert_eq!(fixture.attempts(), 5);
}

#[test]
fn out_of_order_insights_pages_stay_within_the_run_cap_and_transport_width() {
    let mut fixture = Fixture::new();
    let scope = fixture.scope();
    let operation = fixture.start(insights(None));
    let page_one = fixture.wire(0, scope, "GET", RUN_QUERY, "listWorkflowRuns");
    let mut rows = vec![r#"{"id":1,"status":"queued"}"#; 100];
    rows[0] = r#"{"id":2,"status":"completed","conclusion":"success","updated_at":"2026-04-15T12:00:02Z"}"#;
    let first = format!(
        r#"{{"total_count":1100,"workflow_runs":[{}]}}"#,
        rows.join(",")
    );
    rows[0] = rows[1];
    let remaining = format!(
        r#"{{"total_count":1100,"workflow_runs":[{}]}}"#,
        rows.join(",")
    );
    assert_eq!(fixture.reply(page_one, first.as_bytes()), None);
    assert_eq!(fixture.attempts(), 9);
    let attempt_for = |fixture: &Fixture, page: usize| {
        let target = RUN_QUERY.replace("&page=1&", &format!("&page={page}&"));
        fixture.wire(page - 1, scope, "GET", &target, "listWorkflowRuns")
    };

    for page in (3..=9).rev().chain([10]) {
        let attempt = attempt_for(&fixture, page);
        assert_eq!(fixture.reply(attempt, remaining.as_bytes()), None);
        assert_eq!(fixture.attempts(), 10);
    }
    let page_two = attempt_for(&fixture, 2);
    let terminal = fixture.reply(page_two, remaining.as_bytes()).unwrap();
    let dashboard = report(terminal, operation, scope);
    assert_eq!(dashboard.summary.total_count(), 1);
    assert_eq!(
        dashboard.result_caps,
        ResultCaps {
            workflow_runs: true,
            jobs: false
        }
    );
    assert_eq!(fixture.attempts(), 10);
}
