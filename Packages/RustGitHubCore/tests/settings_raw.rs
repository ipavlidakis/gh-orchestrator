use gh_rust_github_core::json::{self, ErrorKind};
use gh_rust_github_core::reads::{
    AttemptId, Clock, CredentialScope, LeaseId, Origin, Partition, ReadCoordinator, ReadError,
    ReadPolicy, ReadRequest, ReadScope, SessionIdentity, Transport, Validator,
};
use gh_rust_github_core::settings_catalog::response::{
    FieldConversions, ResponseDecoder, ResponseError,
};
use gh_rust_github_core::settings_catalog::{
    CatalogCollation, CatalogError, CatalogOperation, CatalogPageKind, CatalogProgress,
    CatalogRequest, CatalogResult, Repository, SettingsCatalog,
};
use gh_rust_github_core::settings_insights::jobs::{
    CheckRunBatch, JobCache, JobLoader, JobRequest,
};
use gh_rust_github_core::settings_insights::runs::{InsightsReadError, RunLoader};
use gh_rust_github_core::settings_insights::{DateInterval, ResultCaps};
use std::cell::Cell;
use std::cmp::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SESSION: SessionIdentity = SessionIdentity(1);
const BASE: u64 = 1_776_254_400; // 2026-04-15T12:00:00Z
const RUNS: &[u8] = br#"{
  "total_count": 4,
  "workflow_runs": [
    {"id": 1e0, "status": "completed", "conclusion": " success ", "node_id": "WFR_1", "updated_at": "2026-04-15T12:00:01.750Z", "run_started_at": "2026-04-15T14:00:00.250+02:00"},
    {"id": 2.0, "status": "completed", "conclusion": "failure", "node_id": "WFR/2\"\\\u0001\u00e9", "updated_at": "2026-04-15T12:01:00Z", "created_at": "2026-04-15T12:00:00Z"},
    {"id": 3, "status": "completed", "conclusion": "success", "node_id": null, "updated_at": "2026-04-15T12:01:00Z"},
    {"id": 4, "status": null}
  ]
}"#;

fn instant(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn day_start(time: SystemTime) -> SystemTime {
    let seconds = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
    instant(seconds - seconds % 86_400)
}

#[derive(Default)]
struct FoundationVectors {
    conversions: Cell<usize>,
}

impl FieldConversions for FoundationVectors {
    fn date(&self, value: &str) -> Option<SystemTime> {
        self.conversions.set(self.conversions.get() + 1);
        // Independent expected instants sampled from Foundation's decoder.
        match value {
            "2026-04-15T12:00:00Z" => Some(instant(BASE)),
            "2026-04-15T14:00:00.250+02:00" => Some(instant(BASE) + Duration::from_millis(250)),
            "2026-04-15T12:00:01.750Z" => Some(instant(BASE) + Duration::from_millis(1_750)),
            "2026-04-15T12:01:00Z" => Some(instant(BASE + 60)),
            _ => None,
        }
    }

    fn url(&self, value: &str) -> Option<String> {
        self.conversions.set(self.conversions.get() + 1);
        match value {
            "https://fixture.example/Orbit/App" => Some(value.into()),
            "actions/workflow a.yml" => Some("actions/workflow%20a.yml".into()),
            _ => None,
        }
    }
}

struct FixtureCollation;

impl CatalogCollation for FixtureCollation {
    fn repositories(&self, left: &str, right: &str) -> Ordering {
        left.cmp(right)
    }

    fn display_names(&self, left: &str, right: &str) -> Ordering {
        self.name_key(left).cmp(&self.name_key(right))
    }

    fn name_key(&self, name: &str) -> String {
        name.to_lowercase()
    }
}

struct FixtureClock;

impl Clock for FixtureClock {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

struct NoTransport;

impl Transport for NoTransport {
    fn send(&mut self, _: AttemptId, _: ReadScope, _: &ReadRequest, _: Option<&Validator>) {
        panic!("offline raw fixtures must not send requests");
    }

    fn cancel(&mut self, _: AttemptId) {
        panic!("offline raw fixtures have no transport attempts");
    }
}

fn origin() -> Origin {
    Origin::new("https", "fixture.example", None)
}

fn repo() -> Repository {
    Repository::parse("Orbit/App").unwrap()
}

fn install(reads: &mut ReadCoordinator<FixtureClock, NoTransport>, id: u128) -> ReadScope {
    reads
        .install_credentials(CredentialScope {
            session: SessionIdentity(id),
            lease: LeaseId(id),
        })
        .unwrap();
    reads.scope(Partition::Authenticated).unwrap()
}

fn catalogs() -> (
    SettingsCatalog,
    ReadCoordinator<FixtureClock, NoTransport>,
    ReadScope,
) {
    let mut reads = ReadCoordinator::new(FixtureClock, NoTransport, ReadPolicy::SHARING_ONLY);
    let scope = install(&mut reads, 1);
    let mut catalog = SettingsCatalog::new(origin(), "");
    assert!(catalog.set_scope(Some(scope)).is_empty());
    (catalog, reads, scope)
}

fn raw_catalog(
    catalog: &mut SettingsCatalog,
    request: &CatalogRequest,
    body: &[u8],
    decoder: &ResponseDecoder<'_>,
) -> CatalogProgress {
    catalog.complete_raw(
        request.scope,
        request.id,
        Ok(body),
        decoder,
        &FixtureCollation,
    )
}

fn one_pending(progress: CatalogProgress) -> CatalogRequest {
    match progress {
        CatalogProgress::Pending(mut requests) if requests.len() == 1 => requests.remove(0),
        _ => panic!("expected one planned continuation"),
    }
}

fn run_loader() -> RunLoader {
    RunLoader::new(
        origin(),
        "/api/v3",
        repo(),
        42,
        DateInterval {
            start: instant(BASE - 86_400),
            end: instant(BASE),
        },
        1000,
        SESSION,
    )
    .unwrap()
}

#[test]
fn raw_repository_and_workflow_catalogs_validate_and_project_before_publication() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(2048, &fields);
    let (mut catalog, _, _) = catalogs();
    let request = catalog.start(CatalogOperation::Repositories).unwrap();
    let progress = raw_catalog(
        &mut catalog,
        &request,
        br#"[{"full_name":"Orbit/App"},{"full_name":"orbit/app"},{"full_name":"Orbit/Tools"}]"#,
        &decoder,
    );
    let CatalogProgress::Finished(Ok(CatalogResult::Repositories(repositories))) = progress else {
        panic!("expected a repository result")
    };
    assert_eq!(
        repositories,
        [repo(), Repository::parse("Orbit/Tools").unwrap()]
    );

    let request = catalog.start(CatalogOperation::Workflows(repo())).unwrap();
    let progress = raw_catalog(&mut catalog, &request, br#"{
      "workflows": [{"id":9.007199254740993e15,"name":" CI ","path":".github/ci.yml","state":"active","html_url":"actions/workflow a.yml","badge_url":null}]
    }"#, &decoder);
    let CatalogProgress::Finished(Ok(CatalogResult::Workflows(workflows))) = progress else {
        panic!("expected a workflow result")
    };
    assert_eq!(workflows.len(), 1);
    assert_eq!(workflows[0].id, 9_007_199_254_740_993);
    assert_eq!(workflows[0].name, "CI");
    assert_eq!(
        workflows[0].html_url.as_deref(),
        Some("actions/workflow%20a.yml")
    );
    assert_eq!(workflows[0].badge_url, None);
}

#[test]
fn run_and_job_name_catalogs_apply_integral_values_and_plan_follow_up_pages() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(2048, &fields);
    let (mut catalog, _, _) = catalogs();
    let runs = catalog
        .start(CatalogOperation::JobNames {
            repository: repo(),
            workflow_id: 8,
        })
        .unwrap();
    let first = one_pending(raw_catalog(
        &mut catalog,
        &runs,
        br#"{"workflow_runs":[{"id":1.21e2,"status":null}]}"#,
        &decoder,
    ));
    assert_eq!(first.read.target, "/repos/Orbit/App/actions/runs/121/jobs");
    let second = one_pending(raw_catalog(
        &mut catalog,
        &first,
        br#"{
      "total_count":2.0,"jobs":[{"id":1,"name":" Build ","status":"queued","steps":null}]
    }"#,
        &decoder,
    ));
    assert_eq!(
        second.read.target,
        "/repos/Orbit/App/actions/runs/121/jobs?page=2"
    );
    let progress = raw_catalog(&mut catalog, &second, br#"{
      "total_count":2,"jobs":[{"id":2.0,"name":"Test","status":"completed","steps":[{"number":1e0,"name":"Run","status":"completed"}]}]
    }"#, &decoder);
    let CatalogProgress::Finished(Ok(CatalogResult::JobNames(names))) = progress else {
        panic!("expected job names")
    };
    assert_eq!(names, ["Build", "Test"]);
    assert_eq!(json::parse(b"2.0", 3).unwrap().as_i64(), None);
}

#[test]
fn catalogs_preserve_typed_read_errors_and_ignore_retired_raw_bodies() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(2048, &fields);
    let (mut catalog, mut reads, prior) = catalogs();
    let old = catalog.start(CatalogOperation::Workflows(repo())).unwrap();
    let current = install(&mut reads, 2);
    assert_eq!(catalog.set_scope(Some(current)), [old.id.catalog()]);
    let body = br#"{"workflows":[{"id":1,"name":"CI","path":"ci.yml","state":"active","html_url":"actions/workflow a.yml"}]}"#;
    assert!(matches!(
        raw_catalog(&mut catalog, &old, body, &decoder),
        CatalogProgress::Ignored
    ));
    assert_eq!(fields.conversions.get(), 0);

    let request = catalog.start(CatalogOperation::Workflows(repo())).unwrap();
    assert!(matches!(
        catalog.complete_raw(prior, request.id, Ok(body), &decoder, &FixtureCollation),
        CatalogProgress::Ignored
    ));
    assert!(matches!(
        catalog.complete_raw(
            current,
            request.id,
            Err(ReadError::HttpStatus(403)),
            &decoder,
            &FixtureCollation
        ),
        CatalogProgress::Finished(Err(CatalogError::Read(ReadError::HttpStatus(403))))
    ));
    assert!(matches!(
        raw_catalog(&mut catalog, &request, body, &decoder),
        CatalogProgress::Ignored
    ));
    assert_eq!(fields.conversions.get(), 0);
}

#[test]
fn malformed_shapes_limits_and_optional_values_are_distinct() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(1024, &fields);
    let tight = ResponseDecoder::new(1, &fields);
    assert!(
        matches!(tight.catalog(CatalogPageKind::Repositories, b"[]"), Err(ResponseError::Json(error)) if error.kind == ErrorKind::Size)
    );
    assert!(
        matches!(decoder.catalog(CatalogPageKind::Repositories, br#"[{"full_name":"a/b","full_name":"a/c"}]"#),
        Err(ResponseError::Json(error)) if error.kind == ErrorKind::DuplicateKey)
    );
    assert_eq!(
        decoder.catalog(CatalogPageKind::Repositories, br#"[null]"#),
        Err(ResponseError::InvalidField("repository"))
    );
    for bad in ["1.5", "1e-1", "9223372036854775808", "\"42\""] {
        let body = format!(r#"{{"workflow_runs":[{{"id":{bad}}}]}}"#);
        assert_eq!(
            decoder.catalog(CatalogPageKind::Runs, body.as_bytes()),
            Err(ResponseError::InvalidField("id"))
        );
    }
    assert_eq!(
        decoder.catalog(
            CatalogPageKind::Runs,
            br#"{"workflow_runs":[{"id":1,"created_at":"no timestamp"}]}"#
        ),
        Err(ResponseError::InvalidField("created_at"))
    );
    assert_eq!(decoder.catalog(CatalogPageKind::Jobs, br#"{"jobs":[{"id":1,"name":"Job","status":"queued","steps":[{"number":1,"name":"Run","status":"queued","completed_at":false}]}]}"#), Err(ResponseError::InvalidField("completed_at")));
    assert_eq!(decoder.catalog(CatalogPageKind::Workflows, br#"{"workflows":[{"id":1,"name":"a","path":"x","state":"active","html_url":"https://[broken"}]}"#), Err(ResponseError::InvalidField("html_url")));
}

#[test]
fn raw_runs_preserve_fractional_offset_instants_and_reject_retired_or_duplicate_pages() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(4096, &fields);
    let mut loader = run_loader();
    let page = loader.requests().remove(0).page;
    assert_eq!(
        loader.accept_raw(SessionIdentity(2), page, RUNS, &decoder),
        Err(ResponseError::Admission(
            InsightsReadError::RetiredCredentials
        ))
    );
    assert_eq!(fields.conversions.get(), 0);
    loader.accept_raw(SESSION, page, RUNS, &decoder).unwrap();
    assert_eq!(
        loader.accept_raw(SESSION, page, b"invalid", &decoder),
        Err(ResponseError::Admission(InsightsReadError::UnexpectedPage))
    );
    let report = loader.finish().unwrap().dashboard(day_start);
    assert_eq!(report.summary.success_count, 2);
    assert_eq!(report.summary.failure_count, 1);
    assert_eq!(report.summary.average_duration_seconds, Some(30.75));
    assert_eq!(report.result_caps, ResultCaps::default());
}

#[test]
fn check_run_post_matches_independent_foundation_bytes() {
    let batch = CheckRunBatch {
        batch: 0,
        node_ids: vec!["WFR_1".into(), "WFR/2\"\\\u{1}é".into()],
    };
    let request = batch.request(origin(), "/api/graphql");
    assert_eq!(request.kind.method(), "POST");
    assert_eq!(request.operation, "batchWorkflowRunChecks");
    assert_eq!(request.target, "/api/graphql");
    assert_eq!(request.headers()["accept"], "application/json");
    assert_eq!(request.headers()["content-type"], "application/json");
    assert_eq!(request.headers().len(), 2);
    assert_eq!(
        request.body.as_deref(),
        Some(include_bytes!("fixtures/settings/check_run_post.json").as_slice())
    );
}

#[test]
fn raw_insights_admission_keeps_null_positions_and_rest_fallback() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(4096, &fields);
    let mut runs = run_loader();
    let page = runs.requests().remove(0).page;
    runs.accept_raw(SESSION, page, RUNS, &decoder).unwrap();
    let workflows = runs.finish().unwrap();
    let mut cache = JobCache::new(SESSION);
    let mut jobs = JobLoader::new(&workflows, Some("build"), 1, &cache)
        .unwrap()
        .unwrap();
    let JobRequest::GraphQl(batch) = jobs.requests().remove(0) else {
        panic!("expected GraphQL first")
    };
    assert_eq!(batch.node_ids, ["WFR_1", "WFR/2\"\\\u{1}é"]);
    assert!(jobs.requests().is_empty());
    assert_eq!(
        jobs.accept_raw_batch(
            batch.batch,
            br#"{"errors":[{"message":"access denied"}],"data":{"nodes":[null,null]}}"#,
            &mut cache,
            &decoder,
        ),
        Err(ResponseError::Rejected(vec!["access denied".into()]))
    );
    assert!(jobs.requests().is_empty());
    assert_eq!(
        jobs.accept_raw_batch(
            batch.batch,
            br#"{"data":{"nodes":[null]}}"#,
            &mut cache,
            &decoder
        ),
        Err(ResponseError::Admission(InsightsReadError::InvalidResponse))
    );
    let body = br#"{
      "errors":[{"message":"  "}], "data":{"nodes":[null,{"checkSuite":{"checkRuns":{
        "totalCount":2.0,"nodes":[null,{"name":"Build","status":"COMPLETED","conclusion":"SUCCESS","startedAt":"2026-04-15T14:00:00.250+02:00","completedAt":"2026-04-15T12:00:01.750Z"}]
      }}}]}
    }"#;
    jobs.accept_raw_batch(batch.batch, body, &mut cache, &decoder)
        .unwrap();
    assert_eq!(
        jobs.accept_raw_batch(batch.batch, b"invalid", &mut cache, &decoder),
        Err(ResponseError::Admission(InsightsReadError::UnexpectedPage))
    );
    let JobRequest::Rest(rest) = jobs.requests().remove(0) else {
        panic!("expected REST fallback")
    };
    assert_eq!(
        rest.read.target,
        "/api/v3/repos/Orbit/App/actions/runs/3/jobs?per_page=100&page=1"
    );
    let payload = br#"{"total_count":1,"jobs":[{"id":8,"name":"build","status":"completed","conclusion":"failure","started_at":"2026-04-15T14:00:00.250+02:00","completed_at":"2026-04-15T12:00:01.750Z"}]}"#;
    let mut retired_cache = JobCache::new(SessionIdentity(2));
    assert_eq!(
        jobs.accept_raw_rest(
            rest.run_index,
            rest.page,
            b"invalid",
            &mut retired_cache,
            &decoder
        ),
        Err(ResponseError::Admission(
            InsightsReadError::RetiredCredentials
        ))
    );
    jobs.accept_raw_rest(rest.run_index, rest.page, payload, &mut cache, &decoder)
        .unwrap();
    let report = jobs.finish(str::eq_ignore_ascii_case, day_start).unwrap();
    assert_eq!(report.summary.success_count, 1);
    assert_eq!(report.summary.failure_count, 1);
    assert_eq!(report.summary.average_duration_seconds, Some(1.5));
    assert_eq!(
        report.result_caps,
        ResultCaps {
            workflow_runs: false,
            jobs: true
        }
    );
}

#[test]
fn graphql_rejections_and_malformed_fields_do_not_admit_partial_reports() {
    let fields = FoundationVectors::default();
    let decoder = ResponseDecoder::new(4096, &fields);
    assert!(
        matches!(decoder.check_runs(br#"{"errors":[{"message":"  access denied \n","path":42}],"data":null}"#),
        Err(ResponseError::Rejected(messages)) if messages == ["access denied"])
    );
    assert!(matches!(
        decoder.check_runs(br#"{"errors":[{"message":null}],"data":{"nodes":[]}}"#),
        Err(ResponseError::InvalidField("message"))
    ));
    assert!(matches!(
        decoder.check_runs(br#"{"errors":null,"data":null}"#),
        Err(ResponseError::InvalidField("data"))
    ));
    assert!(matches!(
        decoder
            .check_runs(br#"{"data":{"nodes":[{"checkSuite":{"checkRuns":{"totalCount":0.5}}}]}}"#),
        Err(ResponseError::InvalidField("totalCount"))
    ));
    let absent = decoder.check_runs(br#"{"data":{"nodes":[null,{},{"checkSuite":null},{"checkSuite":{"checkRuns":{"nodes":null,"totalCount":0}}}]}}"#).unwrap();
    assert_eq!(absent.len(), 4);
    assert!(absent[..3].iter().all(Option::is_none));
    let connection = absent[3].as_ref().unwrap();
    assert_eq!(connection.total_count, Some(0));
    assert!(connection.nodes.is_none());
}
