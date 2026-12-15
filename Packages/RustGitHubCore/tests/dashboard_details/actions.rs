use super::*;
use gh_rust_github_core::dashboard_details::{ActionsJobTarget, WorkflowJobsError};

const READ: DetailRead = DetailRead::Checks {
    verdict: gh_rust_github_core::dashboard::Check::Pending,
    context_limit: 9,
};
const REPO: &str = "/repos/elsewhere/library";
const FINISHED: &[u8] = br#"{"workflow_runs":[{"id":99,"name":"CI","status":"COMPLETED","html_url":"https://github.com/elsewhere/library/actions/runs/99"}]}"#;
const RUN_URL: &str = "https://github.com/elsewhere/library/actions/runs/99/job/1";

fn assert_get(fixture: &Fixture, index: usize, operation: &str, target: &str) {
    let traffic = fixture.traffic.0.borrow();
    let sent = &traffic.sends[index];
    assert_eq!(sent.scope.lease(), Some(CREDENTIALS.lease));
    assert_eq!(sent.request.kind.method(), "GET");
    assert_eq!(sent.request.operation, operation);
    assert_eq!(sent.request.target, target);
    assert!(sent.request.body.is_none());
    assert_eq!(
        sent.request.headers().get("accept").unwrap(),
        "application/json"
    );
}

fn send_rest_pair(
    fixture: &mut Fixture,
    corpus: &Corpus,
    row: &DashboardRow,
    checks: &str,
) -> usize {
    let index = fixture.traffic.0.borrow().sends.len();
    let head = &row.reference.as_ref().unwrap().head;
    fixture.start(row, READ).unwrap();
    assert_get(
        fixture,
        index,
        "dashboardCheckRuns",
        &format!("{REPO}/commits/{head}/check-runs?per_page=9"),
    );
    assert_get(
        fixture,
        index + 1,
        "dashboardCommitStatuses",
        &format!("{REPO}/commits/{head}/status?per_page=9"),
    );
    let statuses = corpus.replies(REVIEW, "external").remove(1).1;
    assert!(fixture.reply(index + 1, 200, &statuses).is_empty());
    assert!(fixture.reply(index, 200, checks.as_bytes()).is_empty());
    index + 2
}

fn assert_metadata(fixture: &Fixture, row: &DashboardRow, index: usize) {
    let head = &row.reference.as_ref().unwrap().head;
    assert_get(
        fixture,
        index,
        "dashboardWorkflowRuns",
        &format!("{REPO}/actions/runs?head_sha={head}&per_page=100"),
    );
}

fn rest_checks(row: &DashboardRow, urls: &[&str]) -> String {
    let head = &row.reference.as_ref().unwrap().head;
    let runs = urls.iter().map(|url| format!(
        r#"{{"name":"Build","head_sha":"{head}","status":"completed","conclusion":"success","app":{{"slug":"github-actions"}},"details_url":"{url}"}}"#,
    )).collect::<Vec<_>>().join(",");
    format!(r#"{{"check_runs":[{runs}]}}"#)
}

fn job_page(
    total: Option<usize>,
    ids: impl IntoIterator<Item = usize>,
    first_status: &str,
) -> String {
    let mut entries = Vec::new();
    for id in ids {
        let status = if id == 1 { first_status } else { "completed" };
        entries.push(format!(
            r#"{{"id":{id},"name":"Job {id}","status":"{status}","conclusion":"success","created_at":"2026-10-10T00:00:00Z","html_url":"https://github.com/elsewhere/library/actions/runs/99/job/{id}","steps":[{{"number":2,"name":"Build","status":"{status}","started_at":"2026-10-10T00:00:00Z"}},{{"number":0,"name":"Set up","status":"completed"}}]}}"#,
        ));
    }
    let count = total.map_or(String::new(), |total| format!("\"total_count\":{total},"));
    format!(r#"{{{count}"jobs":[{}]}}"#, entries.join(","))
}

fn finish(fixture: &mut Fixture, corpus: &Corpus, index: usize) -> CheckDetails {
    {
        let traffic = fixture.traffic.0.borrow();
        let request = &traffic.sends[index].request;
        assert_eq!(request.operation, "dashboardConfirmHead");
        assert_eq!(request.body.as_deref(), Some(CONFIRM_BODY));
    }
    let [terminal]: [DetailTerminal; 1] = fixture
        .reply(index, 200, &corpus.replies(REVIEW, "external")[2].1)
        .try_into()
        .unwrap();
    let DetailResult::Checks(details) = terminal.result.unwrap() else {
        panic!("expected checks")
    };
    assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 1);
    details
}

#[test]
fn matches_swift_31_100_101_default_pages_with_jobs_steps_and_confirmation() {
    let corpus = Corpus::new();
    for count in [31usize, 100, 101] {
        let mut fixture = Fixture::new();
        let row = fixture.list(&corpus, REVIEW);
        // Two sibling check runs refer to the same workflow.
        let index = send_rest_pair(
            &mut fixture,
            &corpus,
            &row,
            &rest_checks(&row, &[RUN_URL, RUN_URL]),
        );
        assert_metadata(&fixture, &row, index);
        assert!(fixture.reply(index, 200, FINISHED).is_empty());
        let pages = count.div_ceil(30);
        for page in 1..=pages {
            let suffix = if page == 1 {
                String::new()
            } else {
                format!("?page={page}")
            };
            assert_get(
                &fixture,
                index + page,
                "listWorkflowRunJobs",
                &format!("{REPO}/actions/runs/99/jobs{suffix}"),
            );
            let body = job_page(
                Some(count),
                (30 * (page - 1) + 1)..=(30 * page).min(count),
                "completed",
            );
            assert!(fixture.reply(index + page, 200, body.as_bytes()).is_empty());
        }
        let details = finish(&mut fixture, &corpus, index + pages + 1);
        assert_eq!(details.workflow_runs.len(), 1);
        let run = &details.workflow_runs[0];
        assert_eq!(
            (
                run.id,
                run.name.as_str(),
                run.status.as_str(),
                run.conclusion.as_deref()
            ),
            (99, "CI", "completed", Some("success"))
        );
        assert_eq!(
            run.jobs.iter().map(|job| job.id).collect::<Vec<_>>(),
            (1..=count as i64).collect::<Vec<_>>()
        );
        let job = &run.jobs[0];
        assert_eq!(job.details_url.as_deref(), Some(RUN_URL));
        assert_eq!(job.created_at, Fields.date("2026-10-10T00:00:00Z"));
        assert_eq!(job.steps[0].number, 2);
        assert_eq!(job.steps[0].started_at, job.created_at);
        assert_eq!(
            job.steps[0].details_url.as_deref(),
            Some("https://github.com/elsewhere/library/actions/runs/99/job/1#step:2:1")
        );
        assert_eq!(job.steps[1].details_url.as_deref(), Some(RUN_URL));
        assert_eq!(details.external_checks[0].name, "External CI");
        println!(
            "dashboard enhancement fixture: {count} jobs, {pages} pages, {} requests, zero relisting",
            fixture.traffic.0.borrow().sends.len()
        );
    }
}

#[test]
fn missing_metadata_or_status_and_unsupported_metadata_fall_back_to_graphql() {
    let corpus = Corpus::new();
    for (status, metadata) in [
        (
            200,
            br#"{"workflow_runs":[{"id":100,"status":"completed"}]}"#.as_slice(),
        ),
        (
            200,
            br#"{"workflow_runs":[{"id":99,"name":"missing status"}]}"#,
        ),
        (404, br#"{"message":"Actions unavailable"}"#),
    ] {
        let mut fixture = Fixture::new();
        let row = fixture.list(&corpus, REVIEW);
        let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
        assert_metadata(&fixture, &row, index);
        assert!(fixture.reply(index, status, metadata).is_empty());
        let fallback = graph_contexts(
            &row,
            r#"[
            {"__typename":"StatusContext","context":"Graph status","state":"SUCCESS"},
            {"__typename":"CheckRun","name":"Graph build","status":"COMPLETED",
             "detailsUrl":"https://github.com/elsewhere/library/runs/12",
             "checkSuite":{"workflowRun":{"databaseId":102,"workflow":{"name":"Graph CI"}}}},
            {"__typename":"CheckRun","name":"Unlinked job","status":"QUEUED",
             "detailsUrl":"https://github.com/elsewhere/library/runs/12",
             "checkSuite":{"app":{"slug":"github-actions"}}}
        ]"#,
        );
        assert_fallback(&fixture, index + 1);
        assert!(
            fixture
                .reply(index + 1, 200, fallback.as_bytes())
                .is_empty()
        );
        assert_get(
            &fixture,
            index + 2,
            "listWorkflowRunJobs",
            &format!("{REPO}/actions/runs/102/jobs"),
        );
        assert!(
            fixture
                .reply(
                    index + 2,
                    200,
                    job_page(Some(0), [], "completed").as_bytes()
                )
                .is_empty()
        );
        let details = finish(&mut fixture, &corpus, index + 3);
        assert_eq!(details.workflow_runs[0].id, 102);
        assert_eq!(details.workflow_runs[0].name, "Graph CI");
        assert_eq!(details.workflow_runs[0].status, "COMPLETED");
        assert_eq!(
            details
                .external_checks
                .iter()
                .map(|check| check.name.as_str())
                .collect::<Vec<_>>(),
            ["Unlinked job", "Graph status"]
        );
        assert_eq!(
            details.external_checks[0].actions_target,
            Some(ActionsJobTarget {
                job_id: 12,
                run_id: None
            })
        );
    }
}

#[test]
fn invalid_rest_workflow_links_skip_metadata_and_fallback_checks_stay_repository_scoped() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let invalid = "https://github.com/other/library/actions/runs/99/job/1";
    let index = send_rest_pair(
        &mut fixture,
        &corpus,
        &row,
        &rest_checks(&row, &[RUN_URL, invalid]),
    );
    assert_fallback(&fixture, index);
    let fallback = graph_contexts(
        &row,
        r#"[
        {"__typename":"CheckRun","name":"Other repo","status":"QUEUED",
         "detailsUrl":"https://github.com/other/library/actions/runs/99/job/1",
         "checkSuite":{"app":{"slug":"github-actions"}}},
        {"__typename":"CheckRun","name":"Current repo","status":"QUEUED",
         "detailsUrl":"https://github.com/Elsewhere/Library/actions/runs/99/job/1",
         "checkSuite":{"app":{"slug":"github-actions"}}}
    ]"#,
    );
    assert!(fixture.reply(index, 200, fallback.as_bytes()).is_empty());
    let details = finish(&mut fixture, &corpus, index + 1);
    assert!(details.workflow_runs.is_empty());
    assert!(details.external_checks[0].actions_target.is_none());
    assert_eq!(
        details.external_checks[1].actions_target,
        Some(ActionsJobTarget {
            job_id: 1,
            run_id: Some(99)
        })
    );
}

fn assert_fallback(fixture: &Fixture, index: usize) {
    let traffic = fixture.traffic.0.borrow();
    let request = &traffic.sends[index].request;
    assert_eq!(request.operation, "dashboardChecksFallback");
    let payload = json::parse(request.body.as_deref().unwrap(), MAX_BYTES).unwrap();
    assert!(string(&payload, "query").contains("contexts(first: 9)"));
}

fn graph_contexts(row: &DashboardRow, nodes: &str) -> String {
    let head = &row.reference.as_ref().unwrap().head;
    r#"{"data":{"repository":{"pullRequest":{"headRefOid":"HEAD","statusCheckRollup":{"contexts":{"nodes":NODES}}}}}}"#
        .replace("HEAD", head)
        .replace("NODES", nodes)
}

#[test]
fn same_head_refresh_revalidates_metadata_and_jobs_through_the_shared_coordinator() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let checks = rest_checks(&row, &[RUN_URL]);
    let index = send_rest_pair(&mut fixture, &corpus, &row, &checks);
    let cached = || CacheHeaders {
        etag: Some("\"fixture-run\"".into()),
        ..CacheHeaders::default()
    };
    assert!(
        fixture
            .reply_with_cache(index, 200, FINISHED, cached())
            .is_empty()
    );
    assert!(
        fixture
            .reply_with_cache(
                index + 1,
                200,
                job_page(Some(1), [1], "completed").as_bytes(),
                cached()
            )
            .is_empty()
    );
    let completed = finish(&mut fixture, &corpus, index + 2);
    assert_eq!(completed.workflow_runs[0].status, "completed");

    let index = send_rest_pair(&mut fixture, &corpus, &row, &checks);
    assert_eq!(
        fixture.traffic.0.borrow().sends[index].validator,
        Some(Validator::Etag("\"fixture-run\"".into()))
    );
    assert!(fixture.reply(index, 304, b"").is_empty());
    assert_eq!(
        fixture.traffic.0.borrow().sends[index + 1].validator,
        Some(Validator::Etag("\"fixture-run\"".into()))
    );
    assert!(
        fixture
            .reply(
                index + 1,
                200,
                job_page(Some(1), [1], "in_progress").as_bytes()
            )
            .is_empty()
    );
    let active = finish(&mut fixture, &corpus, index + 2);
    assert_eq!(active.workflow_runs[0].status, "in_progress");
    assert_eq!(active.workflow_runs[0].conclusion, None);
}

#[test]
fn needed_job_pages_require_progress_and_respect_the_configured_cap() {
    let corpus = Corpus::new();
    for (maximum_pages, expected) in [
        (1, WorkflowJobsError::PageLimit),
        (2, WorkflowJobsError::Incomplete),
    ] {
        let mut fixture = Fixture::with_maximum_job_pages(maximum_pages);
        let row = fixture.list(&corpus, REVIEW);
        let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
        assert!(fixture.reply(index, 200, FINISHED).is_empty());
        let body = job_page(Some(2), [1], "completed");
        let mut terminal = fixture.reply(index + 1, 200, body.as_bytes());
        if maximum_pages == 2 {
            assert!(terminal.is_empty());
            terminal = fixture.reply(index + 2, 200, body.as_bytes());
        }
        assert_eq!(
            terminal[0].result,
            Err(DetailError::WorkflowJobs {
                run_id: 99,
                error: expected
            })
        );
        assert_eq!(
            fixture.traffic.0.borrow().sends.len(),
            index + 1 + maximum_pages
        );
    }
}

#[test]
fn job_denial_and_malformed_payload_keep_their_typed_run_failure() {
    let corpus = Corpus::new();
    for (status, body, expected) in [
        (
            403,
            b"{}".as_slice(),
            WorkflowJobsError::Read(ReadError::HttpStatus(403)),
        ),
        (
            200,
            br#"{"jobs":[{"id":12,"name":"no status"}]}"#,
            WorkflowJobsError::InvalidResponse("status"),
        ),
    ] {
        let mut fixture = Fixture::new();
        let row = fixture.list(&corpus, REVIEW);
        let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
        assert!(fixture.reply(index, 200, FINISHED).is_empty());
        assert_eq!(
            fixture.reply(index + 1, status, body)[0].result,
            Err(DetailError::WorkflowJobs {
                run_id: 99,
                error: expected
            })
        );
        assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 2);
    }
}

#[test]
fn retired_or_changed_head_blocks_jobs_or_publication() {
    let corpus = Corpus::new();
    for retire_during_metadata in [true, false] {
        let mut fixture = Fixture::new();
        let row = fixture.list(&corpus, REVIEW);
        let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
        if retire_during_metadata {
            let completions = fixture.switch_account();
            assert_eq!(
                fixture.handle(&completions)[0].result,
                Err(DetailError::ChangedSession)
            );
            assert!(fixture.reply(index, 200, FINISHED).is_empty());
            assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 1);
        } else {
            assert!(fixture.reply(index, 200, FINISHED).is_empty());
            assert!(
                fixture
                    .reply(index + 1, 200, job_page(None, [1], "completed").as_bytes())
                    .is_empty()
            );
            let changed =
                graph_contexts(&row, "[]").replace(&row.reference.unwrap().head, "changed");
            assert_eq!(
                fixture.reply(index + 2, 200, changed.as_bytes())[0].result,
                Err(DetailError::ChangedHead)
            );
            assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 3);
        }
    }
}

#[test]
fn job_fanout_is_bounded_and_out_of_order_results_keep_first_check_order() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let ids = [107, 101, 105, 103, 109, 102, 106, 104, 108];
    let urls =
        ids.map(|id| format!("https://github.com/elsewhere/library/actions/runs/{id}/job/1"));
    let urls: Vec<_> = urls.iter().map(String::as_str).collect();
    let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &urls));
    let runs = ids
        .iter()
        .map(|id| format!(r#"{{"id":{id},"status":"completed"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let metadata = format!(r#"{{"workflow_runs":[{runs}]}}"#);
    assert!(fixture.reply(index, 200, metadata.as_bytes()).is_empty());
    assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 9);
    for slot in (0..8).rev().chain([8]) {
        let send = index + slot + 1;
        assert_get(
            &fixture,
            send,
            "listWorkflowRunJobs",
            &format!("{REPO}/actions/runs/{}/jobs", ids[slot]),
        );
        assert!(fixture.reply(send, 200, br#"{"jobs":[]}"#).is_empty());
    }
    let details = finish(&mut fixture, &corpus, index + 10);
    assert_eq!(
        details
            .workflow_runs
            .iter()
            .map(|run| run.id)
            .collect::<Vec<_>>(),
        ids
    );
}

#[test]
fn metadata_throttle_preserves_the_deadline_and_does_not_fall_back() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
    let limit = RateLimit {
        kind: LimitKind::Secondary,
        status: 403,
        resource: None,
        retry_at: Duration::from_secs(60),
    };
    let attempt = fixture.traffic.0.borrow().sends[index].attempt;
    let completions = fixture.reads.complete(
        attempt,
        Ok(Response {
            status: 403,
            body: Vec::new(),
            cache: CacheHeaders::default(),
            rate_limit: Some(limit.clone()),
        }),
    );
    assert_eq!(
        fixture.handle(&completions)[0].result,
        Err(DetailError::Read(ReadError::RateLimited(limit)))
    );
    assert_eq!(fixture.traffic.0.borrow().sends.len(), index + 1);
}

#[test]
fn jobs_without_totals_use_page_length_and_keep_the_first_occurrence() {
    let corpus = Corpus::new();
    let mut fixture = Fixture::new();
    let row = fixture.list(&corpus, REVIEW);
    let index = send_rest_pair(&mut fixture, &corpus, &row, &rest_checks(&row, &[RUN_URL]));
    assert!(fixture.reply(index, 200, FINISHED).is_empty());
    assert!(
        fixture
            .reply(
                index + 1,
                200,
                job_page(None, 1..=30, "completed").as_bytes()
            )
            .is_empty()
    );
    assert_get(
        &fixture,
        index + 2,
        "listWorkflowRunJobs",
        &format!("{REPO}/actions/runs/99/jobs?page=2"),
    );
    assert!(
        fixture
            .reply(
                index + 2,
                200,
                job_page(None, [1, 31], "in_progress").as_bytes()
            )
            .is_empty()
    );
    let checks = finish(&mut fixture, &corpus, index + 3);
    let run = &checks.workflow_runs[0];
    assert_eq!(
        run.jobs.iter().map(|job| job.id).collect::<Vec<_>>(),
        (1..=31).collect::<Vec<_>>()
    );
    assert_eq!(run.jobs[0].status, "completed");
}
