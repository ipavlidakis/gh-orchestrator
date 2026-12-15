use gh_rust_github_core::reads::{Origin, SessionIdentity};
use gh_rust_github_core::settings_catalog::Repository;
use gh_rust_github_core::settings_insights::jobs::{
    CheckRunBatch, CheckRuns, JobCache, JobLoader, JobRequest, RawJob, RestJobPage, RestJobRequest,
};
use gh_rust_github_core::settings_insights::runs::{
    InsightsReadError, RawRun, RunLoader, RunPage, WorkflowRuns,
};
use gh_rust_github_core::settings_insights::{DateInterval, ResultCaps};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn utc(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn utc_day(time: SystemTime) -> SystemTime {
    let seconds = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
    utc(seconds - seconds % 86_400)
}

fn interval() -> DateInterval {
    DateInterval {
        start: utc(1_773_662_400), // 2026-03-16 12:00 UTC
        end: utc(1_776_254_400),   // 2026-04-15 12:00 UTC
    }
}

fn loader(repo: &str, interval: DateInterval, maximum_runs: usize) -> RunLoader {
    RunLoader::new(
        Origin::new("https", "git.example.test", None),
        "/api/v3/",
        Repository::parse(repo).unwrap(),
        42,
        interval,
        maximum_runs,
        SessionIdentity(1),
    )
    .unwrap()
}

fn completed_run(id: i64, graphql: bool) -> RawRun {
    let completed = interval().end + Duration::from_secs(120);
    RawRun {
        id,
        node_id: graphql.then(|| format!("WFR_{id}")),
        status: "completed".into(),
        conclusion: Some(" success \n".into()),
        updated_at: Some(completed),
        run_started_at: None,
        created_at: Some(completed - Duration::from_secs(600)),
    }
}

fn run_page(
    total_count: Option<i64>,
    ids: impl IntoIterator<Item = i64>,
    graphql: bool,
) -> RunPage {
    RunPage {
        total_count,
        runs: ids
            .into_iter()
            .map(|id| completed_run(id, graphql))
            .collect(),
    }
}

fn fetched_runs(repo: &str, rows: Vec<RawRun>, total_count: i64, max: usize) -> WorkflowRuns {
    let mut loader = loader(repo, interval(), max);
    assert_eq!(loader.requests().len(), 1);
    let mut pages = rows.into_iter();
    loader
        .accept(
            1,
            RunPage {
                total_count: Some(total_count),
                runs: pages.by_ref().take(100).collect(),
            },
        )
        .unwrap();
    for request in loader.requests() {
        loader
            .accept(
                request.page,
                RunPage {
                    total_count: Some(total_count),
                    runs: pages.by_ref().take(100).collect(),
                },
            )
            .unwrap();
    }
    assert_eq!(pages.count(), 0);
    loader.finish().unwrap()
}

fn job(name: &str) -> RawJob {
    let completed = interval().end + Duration::from_secs(300);
    RawJob {
        name: name.into(),
        status: "COMPLETED".into(),
        conclusion: Some(" SUCCESS ".into()),
        started_at: Some(completed - Duration::from_secs(180)),
        completed_at: Some(completed),
    }
}

fn checks(count: i64, nodes: Vec<Option<RawJob>>) -> Option<CheckRuns> {
    Some(CheckRuns {
        total_count: Some(count),
        nodes: Some(nodes),
    })
}

fn batch(request: JobRequest) -> CheckRunBatch {
    match request {
        JobRequest::GraphQl(batch) => batch,
        JobRequest::Rest(_) => panic!("expected a GraphQL job batch"),
    }
}

fn one_rest(loader: &mut JobLoader) -> RestJobRequest {
    let mut requests = loader.requests();
    assert_eq!(requests.len(), 1);
    match requests.remove(0) {
        JobRequest::Rest(request) => request,
        JobRequest::GraphQl(_) => panic!("expected one REST jobs page"),
    }
}

fn selected(loader: JobLoader) -> gh_rust_github_core::settings_insights::Dashboard {
    loader.finish(str::eq_ignore_ascii_case, utc_day).unwrap()
}

fn select_job(runs: &WorkflowRuns, name: &str, max_pages: usize, cache: &JobCache) -> JobLoader {
    JobLoader::new(runs, Some(name), max_pages, cache)
        .unwrap()
        .unwrap()
}

#[test]
fn run_request_preserves_whole_second_creation_window_and_reporting_interval() {
    let dates = DateInterval {
        start: utc(1_709_164_800) + Duration::from_millis(900),
        end: utc(1_709_251_202) + Duration::from_millis(999),
    };
    let mut loader = loader("Orbit/App", dates, 0);
    let request = loader.requests().remove(0);
    assert_eq!(request.page, 1);
    assert_eq!(request.read.kind.method(), "GET");
    assert_eq!(request.read.operation, "listWorkflowRuns");
    assert_eq!(request.read.headers()["accept"], "application/json");
    assert_eq!(request.read.origin.host(), "git.example.test");
    assert_eq!(request.read.body, None);
    assert_eq!(
        request.read.target,
        "/api/v3/repos/Orbit/App/actions/workflows/42/runs?per_page=100&page=1&created=2024-02-29T00:00:00Z..2024-03-01T00:00:02Z"
    );
    assert!(loader.requests().is_empty());
    loader
        .accept(1, run_page(Some(150), [1, 2], false))
        .unwrap();
    assert!(loader.requests().is_empty());
    let report = loader.finish().unwrap().dashboard(utc_day);
    assert_eq!(report.date_interval, dates);
    assert_eq!(report.summary.total_count(), 1);
    assert_eq!(report.summary.average_duration_seconds, Some(600.0));
    assert_eq!(
        report.result_caps,
        ResultCaps {
            workflow_runs: true,
            jobs: false
        }
    );
    assert_eq!(report.data_points[0].day_start, utc_day(interval().end));
}

#[test]
fn known_run_total_prefetches_in_order_and_applies_raw_limit_before_filtering() {
    let mut loader = loader("Orbit/App", interval(), 201);
    assert_eq!(loader.requests().remove(0).page, 1);
    let mut first = run_page(Some(251), 1..=100, false);
    first.runs[0].status = "COMPLETED".into();
    loader.accept(1, first).unwrap();
    let pending = loader.requests();
    assert_eq!(
        pending
            .iter()
            .map(|request| request.page)
            .collect::<Vec<_>>(),
        [2, 3]
    );
    assert!(
        pending[1]
            .read
            .target
            .ends_with("page=3&created=2026-03-16T12:00:00Z..2026-04-15T12:00:00Z")
    );
    let mut last = run_page(Some(200), 201..=251, false);
    last.runs[0].conclusion = Some("cancelled".into());
    last.runs[1].conclusion = Some("failure".into());
    loader.accept(3, last).unwrap();
    assert_eq!(
        loader.accept(3, run_page(None, [], false)),
        Err(InsightsReadError::UnexpectedPage)
    );
    loader
        .accept(2, run_page(Some(3), 101..=200, false))
        .unwrap();
    let report = loader.finish().unwrap().dashboard(utc_day);
    assert_eq!(report.summary.total_count(), 200);
    assert_eq!(report.summary.success_count, 199);
    assert_eq!(report.summary.failure_count, 1);
    assert!(report.result_caps.workflow_runs);
}

#[test]
fn unknown_run_total_stays_serial_and_uses_last_reported_count() {
    let mut loader = loader("Orbit/App", interval(), 1_000);
    loader.requests();
    loader.accept(1, run_page(None, 1..=100, false)).unwrap();
    assert_eq!(loader.requests().remove(0).page, 2);
    assert!(loader.requests().is_empty());
    loader
        .accept(2, run_page(Some(250), 101..=200, false))
        .unwrap();
    let requests = loader.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].page, 3);
    loader.accept(3, run_page(None, [201, 202], false)).unwrap();
    assert!(loader.requests().is_empty());
    let report = loader.finish().unwrap().dashboard(utc_day);
    assert_eq!(report.summary.total_count(), 202);
    assert!(report.result_caps.workflow_runs);
}

#[test]
fn known_run_fanout_is_bounded_even_when_more_pages_are_available() {
    let mut loader = loader("Orbit/App", interval(), 1_000);
    loader.requests();
    loader
        .accept(1, run_page(Some(2_000), 1..=100, true))
        .unwrap();
    let first = loader.requests();
    assert_eq!(
        first.iter().map(|request| request.page).collect::<Vec<_>>(),
        (2..=9).collect::<Vec<_>>()
    );
    assert!(loader.requests().is_empty());
    loader.accept(5, run_page(None, 401..=500, true)).unwrap();
    assert_eq!(loader.requests().remove(0).page, 10);
    assert!(loader.requests().is_empty());
    assert!(loader.finish().is_none());
}

#[test]
fn selects_120_graphql_jobs_in_three_batches_then_rest_and_reuses_all_results() {
    let mut rows: Vec<_> = (1..=120).map(|id| completed_run(id, true)).collect();
    rows.push(completed_run(121, false));
    let runs = fetched_runs("Orbit/App", rows, 121, 1_000);
    let mut cache = JobCache::new(SessionIdentity(1));
    let mut loader = select_job(&runs, " build \n", 10, &cache);
    let batches: Vec<_> = loader.requests().into_iter().map(batch).collect();
    assert_eq!(
        batches
            .iter()
            .map(|batch| batch.node_ids.len())
            .collect::<Vec<_>>(),
        [50, 50, 20]
    );
    assert_eq!(batches[0].node_ids.first().unwrap(), "WFR_1");
    assert_eq!(batches[1].node_ids.first().unwrap(), "WFR_51");
    assert_eq!(batches[2].node_ids.last().unwrap(), "WFR_120");
    assert_eq!(CheckRunBatch::OPERATION, "batchWorkflowRunChecks");
    assert!(batches[0].query().contains("checkRuns(first: 100)"));
    assert!(loader.requests().is_empty());
    for batch in batches.into_iter().rev() {
        let nodes = batch
            .node_ids
            .iter()
            .map(|_| checks(2, vec![Some(job("Build")), Some(job("Lint"))]))
            .collect();
        loader.accept_batch(batch.batch, nodes, &mut cache).unwrap();
    }
    let rest = one_rest(&mut loader);
    assert_eq!(
        rest.read.target,
        "/api/v3/repos/Orbit/App/actions/runs/121/jobs?per_page=100&page=1"
    );
    assert_eq!(rest.read.operation, "listWorkflowRunJobs");
    loader
        .accept_rest(
            rest.run_index,
            rest.page,
            RestJobPage {
                total_count: Some(1),
                jobs: vec![job("Build")],
            },
            &mut cache,
        )
        .unwrap();
    let report = selected(loader);
    assert_eq!(report.summary.total_count(), 121);
    assert_eq!(report.summary.average_duration_seconds, Some(180.0));
    assert_eq!(report.result_caps, ResultCaps::default());

    let differently_cased = fetched_runs(
        "orbit/app",
        (1..=121).map(|id| completed_run(id, id != 121)).collect(),
        121,
        1_000,
    );
    let mut warm = select_job(&differently_cased, "Build", 10, &cache);
    assert!(warm.requests().is_empty());
    assert_eq!(selected(warm), report);
    assert!(matches!(
        JobLoader::new(&runs, Some(" \n"), 10, &cache),
        Ok(None)
    ));
}

#[test]
fn graphql_slices_retry_missing_partial_or_unfinished_nodes_and_retain_complete_caps() {
    let runs = fetched_runs(
        "Orbit/App",
        (1..=7).map(|id| completed_run(id, true)).collect(),
        7,
        1_000,
    );
    let mut cache = JobCache::new(SessionIdentity(1));
    let mut loader = select_job(&runs, "Build", 1, &cache);
    let first = batch(loader.requests().remove(0));
    let mut unfinished = job("Build");
    unfinished.status = "IN_PROGRESS".into();
    loader
        .accept_batch(
            first.batch,
            vec![
                None,
                Some(CheckRuns {
                    total_count: Some(1),
                    nodes: None,
                }),
                checks(2, vec![Some(job("Build"))]),
                checks(1, vec![None]),
                checks(1, vec![Some(unfinished)]),
                checks(1, vec![Some(job("Build"))]),
                checks(101, (0..100).map(|_| Some(job("Build"))).collect()),
            ],
            &mut cache,
        )
        .unwrap();
    let first_report = selected(loader);
    assert_eq!(first_report.summary.total_count(), 102);
    assert_eq!(
        first_report.result_caps,
        ResultCaps {
            workflow_runs: false,
            jobs: true
        }
    );

    let mut refresh = select_job(&runs, "Build", 10, &cache);
    let batch = batch(refresh.requests().remove(0));
    assert_eq!(
        batch.node_ids,
        ["WFR_1", "WFR_2", "WFR_3", "WFR_4", "WFR_5"]
    );
    refresh
        .accept_batch(
            batch.batch,
            (0..5)
                .map(|index| {
                    let count = if index == 2 { 2 } else { 1 };
                    checks(count, (0..count).map(|_| Some(job("Build"))).collect())
                })
                .collect(),
            &mut cache,
        )
        .unwrap();
    let refreshed = selected(refresh);
    assert_eq!(refreshed.summary.total_count(), 107);
    assert!(refreshed.result_caps.jobs);
    let mut warm = select_job(&runs, "Build", 1, &cache);
    assert!(warm.requests().is_empty());
    assert_eq!(selected(warm), refreshed);
}

#[test]
fn rest_caps_use_raw_jobs_and_page_limit_and_completion_invalidate_the_cache() {
    let runs = fetched_runs("Orbit/App", vec![completed_run(1, false)], 2, 1);
    let mut cache = JobCache::new(SessionIdentity(1));
    let mut capped = select_job(&runs, "Build", 1, &cache);
    let rest = one_rest(&mut capped);
    capped
        .accept_rest(
            rest.run_index,
            rest.page,
            RestJobPage {
                total_count: Some(101),
                jobs: (0..100).map(|_| job("Lint")).collect(),
            },
            &mut cache,
        )
        .unwrap();
    assert!(capped.requests().is_empty());
    let report = selected(capped);
    assert_eq!(report.summary.total_count(), 0);
    assert_eq!(
        report.result_caps,
        ResultCaps {
            workflow_runs: true,
            jobs: true
        }
    );

    let mut warm = select_job(&runs, "Lint", 1, &cache);
    assert!(warm.requests().is_empty());
    assert_eq!(selected(warm).summary.total_count(), 100);

    let mut expanded = select_job(&runs, "Build", 2, &cache);
    let first = one_rest(&mut expanded);
    expanded
        .accept_rest(
            first.run_index,
            first.page,
            RestJobPage {
                total_count: Some(101),
                jobs: (0..100).map(|_| job("Lint")).collect(),
            },
            &mut cache,
        )
        .unwrap();
    let next = one_rest(&mut expanded);
    assert_eq!(
        next.read.target,
        "/api/v3/repos/Orbit/App/actions/runs/1/jobs?per_page=100&page=2"
    );
    expanded
        .accept_rest(
            next.run_index,
            next.page,
            RestJobPage {
                total_count: None,
                jobs: vec![job("Build")],
            },
            &mut cache,
        )
        .unwrap();
    let report = selected(expanded);
    assert_eq!(report.summary.total_count(), 1);
    assert_eq!(
        report.result_caps,
        ResultCaps {
            workflow_runs: true,
            jobs: false
        }
    );

    let mut rerun = completed_run(1, false);
    rerun.updated_at = rerun.updated_at.map(|time| time + Duration::from_secs(1));
    let runs = fetched_runs("Orbit/App", vec![rerun], 1, 1);
    let mut refresh = select_job(&runs, "Build", 2, &cache);
    assert_eq!(one_rest(&mut refresh).page, 1);
}

#[test]
fn graph_batch_fanout_and_rest_fallback_wait_for_admitted_pages() {
    let mut rows: Vec<_> = (1..=201).map(|id| completed_run(id, true)).collect();
    rows.push(completed_run(202, false));
    let runs = fetched_runs("Orbit/App", rows, 202, 1_000);
    let mut first_cache = JobCache::new(SessionIdentity(1));
    let mut current = JobCache::new(SessionIdentity(2));
    assert!(matches!(
        JobLoader::new(&runs, Some("Build"), 10, &current),
        Err(InsightsReadError::RetiredCredentials)
    ));
    let mut loader = select_job(&runs, "Build", 10, &first_cache);
    let first = loader.requests().into_iter().map(batch).collect::<Vec<_>>();
    assert_eq!(first.len(), 4);
    assert!(loader.requests().is_empty());
    assert_eq!(
        loader.accept_batch(first[0].batch, vec![], &mut current),
        Err(InsightsReadError::RetiredCredentials)
    );
    assert_eq!(
        loader.accept_batch(
            first[0].batch,
            vec![checks(1, vec![Some(job("Build"))])],
            &mut first_cache
        ),
        Err(InsightsReadError::InvalidResponse)
    );
    assert!(loader.requests().is_empty());
    assert!(loader.finish(str::eq_ignore_ascii_case, utc_day).is_none());

    let mut retry = select_job(&runs, "Build", 10, &first_cache);
    let first = retry.requests().into_iter().map(batch).collect::<Vec<_>>();
    assert_eq!(first[0].node_ids.first().unwrap(), "WFR_1");
    retry
        .accept_batch(
            first[0].batch,
            (0..50).map(|_| checks(0, vec![])).collect(),
            &mut first_cache,
        )
        .unwrap();
    let mut last = retry.requests();
    assert_eq!(last.len(), 1);
    assert_eq!(batch(last.remove(0)).node_ids, ["WFR_201"]);
    assert!(retry.requests().is_empty());
}

#[test]
fn rest_fanout_keeps_a_run_slot_until_its_last_page() {
    let runs = fetched_runs(
        "Orbit/App",
        (1..=10).map(|id| completed_run(id, false)).collect(),
        10,
        1_000,
    );
    let mut cache = JobCache::new(SessionIdentity(1));
    let mut loader = select_job(&runs, "Build", 2, &cache);
    let mut ready = loader.requests();
    assert_eq!(ready.len(), 8);
    assert!(loader.requests().is_empty());
    let JobRequest::Rest(first) = ready.remove(0) else {
        panic!("expected a REST request")
    };
    assert_eq!((first.run_index, first.page), (0, 1));
    loader
        .accept_rest(
            first.run_index,
            first.page,
            RestJobPage {
                total_count: Some(101),
                jobs: (0..100).map(|_| job("Build")).collect(),
            },
            &mut cache,
        )
        .unwrap();
    let next = one_rest(&mut loader);
    assert_eq!((next.run_index, next.page), (0, 2));
    loader
        .accept_rest(
            next.run_index,
            next.page,
            RestJobPage {
                total_count: None,
                jobs: vec![job("Build")],
            },
            &mut cache,
        )
        .unwrap();
    let successor = one_rest(&mut loader);
    assert_eq!((successor.run_index, successor.page), (8, 1));

    let empty = fetched_runs("Orbit/App", vec![], 0, 1_000);
    let mut no_jobs = select_job(&empty, "Build", 2, &cache);
    assert!(no_jobs.requests().is_empty());
    let report = selected(no_jobs);
    assert_eq!(report.summary.total_count(), 0);
    assert_eq!(report.result_caps, ResultCaps::default());
}
