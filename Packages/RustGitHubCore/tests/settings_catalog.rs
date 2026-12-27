use gh_rust_github_core::reads::{
    AttemptId, CacheHeaders, Clock, CredentialScope, LeaseId, Origin, Partition, ReadCoordinator,
    ReadError, ReadPolicy, ReadRequest, ReadScope, Response, SessionIdentity, Transport, Validator,
};
use gh_rust_github_core::settings_catalog::{
    CatalogCollation, CatalogError, CatalogOperation, CatalogPage, CatalogPageKind,
    CatalogProgress, CatalogRequest, CatalogResult, Job, Repository, SettingsCatalog, Workflow,
};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;
use std::time::Duration;

const REPOSITORY_PAGE_1: &str = "/api/v3/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=1";
const REPOSITORY_PAGE_2: &str = "/api/v3/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=2";

struct FixtureCollation;

impl CatalogCollation for FixtureCollation {
    fn repositories(&self, left: &str, right: &str) -> Ordering {
        // Fixture-only order for the two name families used by these tests.
        // Foundation supplies full localized standard collation in the product.
        fn fixture_key(name: &str) -> (String, u32) {
            let name = name.to_ascii_lowercase();
            let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
            (
                prefix.into(),
                name[prefix.len()..].parse().unwrap_or_default(),
            )
        }
        fixture_key(left).cmp(&fixture_key(right))
    }

    fn display_names(&self, left: &str, right: &str) -> Ordering {
        self.name_key(left).cmp(&self.name_key(right))
    }

    fn name_key(&self, name: &str) -> String {
        // Cover the canonically equivalent pair present in the fixture.
        name.to_lowercase().replace("e\u{301}", "é")
    }
}

struct FixtureClock;

impl Clock for FixtureClock {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Default)]
struct NoTransport;

impl Transport for NoTransport {
    fn send(&mut self, _: AttemptId, _: ReadScope, _: &ReadRequest, _: Option<&Validator>) {
        panic!("typed fixtures must never use live transport");
    }

    fn cancel(&mut self, _: AttemptId) {
        panic!("typed fixtures generate no transport attempts");
    }
}

fn install(reads: &mut ReadCoordinator<FixtureClock, impl Transport>, id: u128) -> ReadScope {
    reads
        .install_credentials(CredentialScope {
            session: SessionIdentity(id),
            lease: LeaseId(id),
        })
        .unwrap();
    reads.scope(Partition::Authenticated).unwrap()
}

fn fixture() -> (
    SettingsCatalog,
    ReadCoordinator<FixtureClock, NoTransport>,
    ReadScope,
) {
    let mut reads = ReadCoordinator::new(FixtureClock, NoTransport, ReadPolicy::SHARING_ONLY);
    let scope = install(&mut reads, 1);
    let mut catalog =
        SettingsCatalog::new(Origin::new("https", "git.example.test", None), "/api/v3/");
    assert!(catalog.set_scope(Some(scope)).is_empty());
    (catalog, reads, scope)
}

fn repo(name: &str) -> Repository {
    Repository::parse(name).unwrap()
}

fn assert_get(
    request: &CatalogRequest,
    scope: ReadScope,
    kind: CatalogPageKind,
    operation: &str,
    path: &str,
) {
    assert_eq!(request.scope, scope);
    assert_eq!(request.page_kind, kind);
    assert_eq!(request.read.origin.host(), "git.example.test");
    assert_eq!(request.read.kind.method(), "GET");
    assert_eq!(request.read.body, None);
    assert_eq!(request.read.operation, operation);
    assert_eq!(request.read.target, path);
    assert_eq!(request.read.headers().len(), 1);
    assert_eq!(request.read.headers()["accept"], "application/json");
}

fn reply(
    catalog: &mut SettingsCatalog,
    request: &CatalogRequest,
    page: CatalogPage,
) -> CatalogProgress {
    catalog.complete(request.scope, request.id, Ok(page), &FixtureCollation)
}

fn next(progress: CatalogProgress) -> Vec<CatalogRequest> {
    match progress {
        CatalogProgress::Pending(requests) => requests,
        CatalogProgress::Finished(result) => panic!("unexpected terminal result {result:?}"),
        CatalogProgress::Ignored => panic!("response was unexpectedly ignored"),
    }
}

fn one(progress: CatalogProgress) -> CatalogRequest {
    let mut requests = next(progress);
    assert_eq!(requests.len(), 1);
    requests.remove(0)
}

fn finished(progress: CatalogProgress) -> Result<CatalogResult, CatalogError> {
    match progress {
        CatalogProgress::Finished(result) => result,
        CatalogProgress::Pending(_) => panic!("unexpected continuation"),
        CatalogProgress::Ignored => panic!("response was unexpectedly ignored"),
    }
}

fn repository_page() -> Vec<String> {
    (1..=100).rev().map(|n| format!("Orbit/Repo{n}")).collect()
}

fn job(id: i64, name: &str) -> Job {
    Job {
        id,
        name: name.into(),
    }
}

fn jobs(total_count: Option<i64>, jobs: Vec<Job>) -> CatalogPage {
    CatalogPage::Jobs { total_count, jobs }
}

fn start_jobs(catalog: &mut SettingsCatalog, repository: &str, workflow_id: i64) -> CatalogRequest {
    catalog
        .start(CatalogOperation::JobNames {
            repository: repo(repository),
            workflow_id,
        })
        .unwrap()
}

fn workflow(id: i64, name: &str, state: &str) -> Workflow {
    Workflow {
        id,
        name: name.into(),
        path: format!(".github/workflows/{id}.yml"),
        state: state.into(),
        html_url: Some(format!(
            "https://github.example.test/Orbit/App/actions/workflows/{id}.yml"
        )),
        badge_url: Some(format!(
            "https://github.example.test/Orbit/App/actions/workflows/{id}.yml/badge.svg"
        )),
    }
}

#[test]
fn repository_discovery_matches_two_page_reference_and_keeps_first_spelling() {
    let (mut catalog, _, scope) = fixture();
    let first = catalog.start(CatalogOperation::Repositories).unwrap();
    assert_get(
        &first,
        scope,
        CatalogPageKind::Repositories,
        "listRepositories",
        REPOSITORY_PAGE_1,
    );
    let second = one(reply(
        &mut catalog,
        &first,
        CatalogPage::Repositories(repository_page()),
    ));
    assert_get(
        &second,
        scope,
        CatalogPageKind::Repositories,
        "listRepositories",
        REPOSITORY_PAGE_2,
    );
    assert!(matches!(
        reply(&mut catalog, &first, CatalogPage::Repositories(vec![])),
        CatalogProgress::Ignored
    ));

    let result = finished(reply(
        &mut catalog,
        &second,
        CatalogPage::Repositories(vec!["orbit/repo1".into(), "Orbit/App".into()]),
    ))
    .unwrap();
    let CatalogResult::Repositories(repositories) = result else {
        panic!("expected repositories")
    };
    assert_eq!(repositories.len(), 101);
    assert_eq!(repositories[0].full_name(), "Orbit/App");
    assert_eq!(repositories[1].full_name(), "Orbit/Repo1");
    assert_eq!(repositories[2].full_name(), "Orbit/Repo2");
    assert_eq!(repositories[10].full_name(), "Orbit/Repo10");
    assert_eq!(repositories[100].full_name(), "Orbit/Repo100");
}

#[test]
fn compatibility_fetch_is_identical_for_nil_and_rejects_any_cursor() {
    let (mut catalog, _, scope) = fixture();
    let first = catalog
        .start(CatalogOperation::CompatibilityRepositories { after: None })
        .unwrap();
    assert_get(
        &first,
        scope,
        CatalogPageKind::Repositories,
        "listRepositories",
        REPOSITORY_PAGE_1,
    );
    assert_eq!(
        finished(reply(
            &mut catalog,
            &first,
            CatalogPage::Repositories(vec!["Orbit/App".into()])
        )),
        Ok(CatalogResult::Repositories(vec![repo("Orbit/App")])),
    );
    assert!(matches!(
        catalog.start(CatalogOperation::CompatibilityRepositories {
            after: Some(String::new())
        }),
        Err(CatalogError::Unavailable),
    ));
}

#[test]
fn compatibility_and_discovery_share_a_wire_read_with_separate_cancellation() {
    #[derive(Default)]
    struct Wire {
        attempts: Vec<(AttemptId, ReadScope, String)>,
        canceled: Vec<AttemptId>,
    }

    #[derive(Clone, Default)]
    struct RecordingTransport(Rc<RefCell<Wire>>);

    impl Transport for RecordingTransport {
        fn send(
            &mut self,
            attempt: AttemptId,
            scope: ReadScope,
            request: &ReadRequest,
            _: Option<&Validator>,
        ) {
            self.0
                .borrow_mut()
                .attempts
                .push((attempt, scope, request.target.clone()));
        }

        fn cancel(&mut self, attempt: AttemptId) {
            self.0.borrow_mut().canceled.push(attempt);
        }
    }

    let wire = RecordingTransport::default();
    let mut reads = ReadCoordinator::new(FixtureClock, wire.clone(), ReadPolicy::SHARING_ONLY);
    let scope = install(&mut reads, 1);
    let mut catalog =
        SettingsCatalog::new(Origin::new("https", "git.example.test", None), "/api/v3");
    catalog.set_scope(Some(scope));
    let discovery = catalog.start(CatalogOperation::Repositories).unwrap();
    let compatibility = catalog
        .start(CatalogOperation::CompatibilityRepositories { after: None })
        .unwrap();
    let discovery_subscription = reads
        .subscribe(discovery.scope, discovery.read.clone())
        .unwrap();
    let compatibility_subscription = reads
        .subscribe(compatibility.scope, compatibility.read)
        .unwrap();
    let attempt = {
        let recorded = wire.0.borrow();
        assert_eq!(recorded.attempts.len(), 1);
        let (attempt, issuing_scope, path) = &recorded.attempts[0];
        assert_eq!((*issuing_scope, path.as_str()), (scope, REPOSITORY_PAGE_1));
        *attempt
    };
    assert!(catalog.cancel(compatibility.id.catalog()));
    assert_eq!(
        reads.cancel(compatibility_subscription).unwrap().result,
        Err(ReadError::Cancelled)
    );
    assert!(wire.0.borrow().canceled.is_empty());

    let completions = reads.complete(
        attempt,
        Ok(Response {
            status: 200,
            body: b"fixture:orbit-app".to_vec(),
            cache: CacheHeaders::default(),
            rate_limit: None,
        }),
    );
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0].subscription, discovery_subscription);
    assert_eq!(completions[0].scope, scope);
    assert_eq!(
        completions[0].result.as_deref(),
        Ok(b"fixture:orbit-app".as_slice())
    );
    assert_eq!(
        finished(reply(
            &mut catalog,
            &discovery,
            CatalogPage::Repositories(vec!["Orbit/App".into()])
        )),
        Ok(CatalogResult::Repositories(vec![repo("Orbit/App")]))
    );
    assert_eq!(wire.0.borrow().attempts.len(), 1);
}

#[test]
fn invalid_names_and_repeated_full_pages_fail_without_partial_repositories() {
    let (mut catalog, _, _) = fixture();
    for invalid in [
        "Orbit/../App",
        "Orbit/%2e%2e",
        "Orbit/..",
        "Orbit/",
        "/App",
        "Orbit/App?x=y",
    ] {
        assert_eq!(
            Repository::parse(invalid),
            Err(CatalogError::InvalidRepository)
        );
    }
    assert_eq!(repo(" Orbit / App \n").full_name(), "Orbit/App");
    let first = catalog.start(CatalogOperation::Repositories).unwrap();
    let second = one(reply(
        &mut catalog,
        &first,
        CatalogPage::Repositories(repository_page()),
    ));
    assert_eq!(
        finished(reply(
            &mut catalog,
            &second,
            CatalogPage::Repositories(repository_page())
        )),
        Err(CatalogError::InvalidResponse),
    );
    let retry = catalog.start(CatalogOperation::Repositories).unwrap();
    assert_eq!(
        finished(reply(
            &mut catalog,
            &retry,
            CatalogPage::Repositories(vec!["Orbit/App".into(), "Orbit/..".into()])
        )),
        Err(CatalogError::InvalidResponse),
    );
}

#[test]
fn workflow_catalog_sorts_retains_metadata_and_preserves_a_denied_status() {
    let (mut catalog, _, scope) = fixture();
    let request = catalog
        .start(CatalogOperation::Workflows(repo("Orbit/App")))
        .unwrap();
    assert_get(
        &request,
        scope,
        CatalogPageKind::Workflows,
        "listWorkflows",
        "/api/v3/repos/Orbit/App/actions/workflows",
    );
    let workflows = vec![
        workflow(42, " CI \n", "active"),
        workflow(9, " \n", "active"),
        workflow(11, "ci", "active"),
        workflow(2, "Alpha", "disabled_manually"),
        workflow(17, "Café", "active"),
        workflow(18, "CAFE\u{301}", "active"),
    ];
    let result = finished(reply(
        &mut catalog,
        &request,
        CatalogPage::Workflows(workflows),
    ));
    assert_eq!(
        result,
        Ok(CatalogResult::Workflows(vec![
            workflow(2, "Alpha", "disabled_manually"),
            workflow(17, "Café", "active"),
            workflow(42, "CI", "active"),
        ]))
    );

    let denied = catalog
        .start(CatalogOperation::Workflows(repo("Orbit/Forbidden")))
        .unwrap();
    assert_eq!(
        denied.read.target,
        "/api/v3/repos/Orbit/Forbidden/actions/workflows"
    );
    let error = CatalogError::Read(ReadError::HttpStatus(403));
    assert_eq!(
        finished(catalog.complete(scope, denied.id, Err(error), &FixtureCollation)),
        Err(CatalogError::Read(ReadError::HttpStatus(403)))
    );
}

#[test]
fn job_names_sample_five_runs_and_page_independently_in_sample_order() {
    let (mut catalog, _, scope) = fixture();
    let runs = start_jobs(&mut catalog, "Orbit/App", 42);
    assert_get(
        &runs,
        scope,
        CatalogPageKind::Runs,
        "listWorkflowRuns",
        "/api/v3/repos/Orbit/App/actions/workflows/42/runs",
    );
    let first_pages = next(reply(
        &mut catalog,
        &runs,
        CatalogPage::Runs(vec![11, 12, 13, 14, 15, 16, 17]),
    ));
    assert_eq!(first_pages.len(), 5);
    for (request, run_id) in first_pages.iter().zip(11..=15) {
        assert_get(
            request,
            scope,
            CatalogPageKind::Jobs,
            "listWorkflowRunJobs",
            &format!("/api/v3/repos/Orbit/App/actions/runs/{run_id}/jobs"),
        );
    }

    // Completing a later run first may not change which display spelling wins.
    assert!(
        next(reply(
            &mut catalog,
            &first_pages[1],
            jobs(Some(1), vec![job(4, "BUILD")])
        ))
        .is_empty()
    );
    let page_two = one(reply(
        &mut catalog,
        &first_pages[0],
        jobs(Some(3), vec![job(1, " Build \n"), job(2, "Lint")]),
    ));
    assert_get(
        &page_two,
        scope,
        CatalogPageKind::Jobs,
        "listWorkflowRunJobs",
        "/api/v3/repos/Orbit/App/actions/runs/11/jobs?page=2",
    );
    assert!(
        next(reply(
            &mut catalog,
            &page_two,
            jobs(Some(3), vec![job(2, "Duplicate ID"), job(3, "Test")])
        ))
        .is_empty()
    );

    let page_two = one(reply(
        &mut catalog,
        &first_pages[2],
        jobs(None, (1..=30).map(|id| job(id, " ")).collect()),
    ));
    assert_get(
        &page_two,
        scope,
        CatalogPageKind::Jobs,
        "listWorkflowRunJobs",
        "/api/v3/repos/Orbit/App/actions/runs/13/jobs?page=2",
    );
    assert!(next(reply(&mut catalog, &page_two, jobs(None, vec![]))).is_empty());
    assert!(next(reply(&mut catalog, &first_pages[3], jobs(Some(0), vec![]))).is_empty());
    assert_eq!(
        finished(reply(
            &mut catalog,
            &first_pages[4],
            jobs(None, vec![job(1, " TeST ")])
        )),
        Ok(CatalogResult::JobNames(vec![
            "Build".into(),
            "Lint".into(),
            "Test".into()
        ])),
    );
}

#[test]
fn empty_run_list_schedules_no_job_reads_and_repeated_jobs_fail_if_more_expected() {
    let (mut catalog, _, _) = fixture();
    let runs = start_jobs(&mut catalog, "Orbit/App", 42);
    assert_eq!(
        finished(reply(&mut catalog, &runs, CatalogPage::Runs(vec![]))),
        Ok(CatalogResult::JobNames(vec![]))
    );

    let runs = start_jobs(&mut catalog, "Orbit/App", 42);
    let mut requests = next(reply(&mut catalog, &runs, CatalogPage::Runs(vec![11, 12])));
    let sibling = requests.pop().unwrap();
    let first = requests.pop().unwrap();
    let second = one(reply(
        &mut catalog,
        &first,
        jobs(Some(2), vec![job(1, "Build")]),
    ));
    assert_eq!(
        finished(reply(
            &mut catalog,
            &second,
            jobs(Some(2), vec![job(1, "Build")])
        )),
        Err(CatalogError::InvalidResponse)
    );
    assert!(matches!(
        reply(&mut catalog, &sibling, jobs(Some(1), vec![job(2, "Lint")])),
        CatalogProgress::Ignored
    ));
}

#[test]
fn account_replacement_retires_discovery_and_other_catalog_reads() {
    let (mut catalog, mut reads, old_scope) = fixture();
    let discovery = catalog.start(CatalogOperation::Repositories).unwrap();
    let held = one(reply(
        &mut catalog,
        &discovery,
        CatalogPage::Repositories(repository_page()),
    ));
    let old_workflows = catalog
        .start(CatalogOperation::Workflows(repo("Orbit/App")))
        .unwrap();
    assert!(catalog.set_scope(Some(old_scope)).is_empty());
    let new_scope = install(&mut reads, 2);
    assert!(!reads.is_current(old_scope));
    assert_eq!(
        catalog.set_scope(Some(new_scope)),
        vec![held.id.catalog(), old_workflows.id.catalog()]
    );
    assert!(!catalog.is_pending(&held));
    assert!(!catalog.is_pending(&old_workflows));

    let replacement = catalog.start(CatalogOperation::Repositories).unwrap();
    assert_get(
        &replacement,
        new_scope,
        CatalogPageKind::Repositories,
        "listRepositories",
        REPOSITORY_PAGE_1,
    );
    assert!(matches!(
        reply(
            &mut catalog,
            &held,
            CatalogPage::Repositories(vec!["Old/Account".into()])
        ),
        CatalogProgress::Ignored
    ));
    assert!(matches!(
        catalog.complete(
            old_scope,
            replacement.id,
            Ok(CatalogPage::Repositories(vec![])),
            &FixtureCollation
        ),
        CatalogProgress::Ignored,
    ));
    assert_eq!(
        finished(reply(
            &mut catalog,
            &replacement,
            CatalogPage::Repositories(vec!["New/Account".into()])
        )),
        Ok(CatalogResult::Repositories(vec![repo("New/Account")]))
    );
    let anonymous = reads.scope(Partition::Anonymous).unwrap();
    assert!(catalog.set_scope(Some(anonymous)).is_empty());
    assert!(matches!(
        catalog.start(CatalogOperation::Repositories),
        Err(CatalogError::Unauthenticated)
    ));
}

#[test]
fn workflow_cancellation_and_repository_removal_leave_other_scopes_intact() {
    let (mut catalog, _, scope) = fixture();
    let discovered = catalog.start(CatalogOperation::Repositories).unwrap();
    let work = catalog
        .start(CatalogOperation::Workflows(repo("Orbit/App")))
        .unwrap();
    let other = catalog
        .start(CatalogOperation::Workflows(repo("Orbit/Other")))
        .unwrap();
    let old = start_jobs(&mut catalog, "Orbit/App", 42);
    let still_selected = start_jobs(&mut catalog, "Orbit/App", 43);
    assert!(catalog.cancel(old.id.catalog()));
    assert!(matches!(
        reply(&mut catalog, &old, CatalogPage::Runs(vec![11])),
        CatalogProgress::Ignored
    ));
    let held = one(reply(
        &mut catalog,
        &still_selected,
        CatalogPage::Runs(vec![12]),
    ));
    assert_get(
        &held,
        scope,
        CatalogPageKind::Jobs,
        "listWorkflowRunJobs",
        "/api/v3/repos/Orbit/App/actions/runs/12/jobs",
    );
    assert!(catalog.is_pending(&held));
    assert_eq!(
        catalog.remove_repository(&repo("ORBIT/APP")),
        vec![work.id.catalog(), held.id.catalog()]
    );
    let readded = start_jobs(&mut catalog, "Orbit/App", 43);
    assert!(!catalog.is_pending(&held));
    assert!(catalog.is_pending(&readded));
    assert!(catalog.is_pending(&discovered));
    assert!(catalog.is_pending(&other));
    assert!(matches!(
        reply(&mut catalog, &held, jobs(Some(1), vec![job(2, "Retired")])),
        CatalogProgress::Ignored
    ));

    let current = one(reply(&mut catalog, &readded, CatalogPage::Runs(vec![12])));
    assert_eq!(
        finished(reply(
            &mut catalog,
            &current,
            jobs(Some(1), vec![job(2, "Current")])
        )),
        Ok(CatalogResult::JobNames(vec!["Current".into()]))
    );
    assert_eq!(
        finished(reply(&mut catalog, &other, CatalogPage::Workflows(vec![]))),
        Ok(CatalogResult::Workflows(vec![]))
    );
    assert_eq!(
        finished(reply(
            &mut catalog,
            &discovered,
            CatalogPage::Repositories(vec!["Orbit/App".into()])
        )),
        Ok(CatalogResult::Repositories(vec![repo("Orbit/App")]))
    );
}

#[test]
fn repository_check_reads_one_exact_path_and_returns_the_canonical_name() {
    let (mut catalog, _, scope) = fixture();
    let mut check = |response| {
        let request = catalog
            .start(CatalogOperation::Repository(repo("orbit/app")))
            .unwrap();
        assert_get(
            &request,
            scope,
            CatalogPageKind::Repository,
            "getRepository",
            "/api/v3/repos/orbit/app",
        );
        finished(catalog.complete(scope, request.id, response, &FixtureCollation))
    };
    assert_eq!(
        check(Ok(CatalogPage::Repository("Orbit/App".into()))),
        Ok(CatalogResult::Repository(repo("Orbit/App")))
    );
    for name in ["Orbit/Other", "Orbit/App/extra", ""] {
        assert_eq!(
            check(Ok(CatalogPage::Repository(name.into()))),
            Err(CatalogError::InvalidResponse)
        );
    }
    let missing = CatalogError::Read(ReadError::HttpStatus(404));
    assert_eq!(
        check(Err(missing)),
        Err(CatalogError::Read(ReadError::HttpStatus(404)))
    );
    for name in [
        "orbit",
        "orbit/",
        "/app",
        "orbit/..",
        "orbit/a b",
        "orbit/app?x",
        "orbit/app/pulls",
        "orbit/é",
    ] {
        assert_eq!(
            Repository::parse(name),
            Err(CatalogError::InvalidRepository)
        );
    }
}
