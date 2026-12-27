use super::*;

const RUNS: Trigger = Trigger::WorkflowRunCompleted;
const JOBS: Trigger = Trigger::WorkflowJobCompleted;

fn suite(id: i64, run: i64, name: &str, repository: &str) -> String {
    format!(
        r#"{{"id":"suite-{id}","status":"COMPLETED","workflowRun":{{"resourcePath":"/{repository}/actions/runs/{run}","workflow":{{"name":"{name}"}}}}}}"#
    )
}

fn head_only(head: &str, oid: &str, suites: &str) -> String {
    format!(
        r#""headRefOid":"{head}","commits":{{"nodes":[{{"commit":{{"oid":"{oid}","checkSuites":{suites}}}}}]}}"#
    )
}

fn pull(number: i64, suites: &str) -> String {
    row(
        number,
        &format!(",{}", head_only("same-head", "same-head", suites)),
    )
}

fn suite_page(head: &str, oid: &str, suites: &str) -> String {
    let fields = head_only(head, oid, suites);
    format!(r#"{{"data":{{"repository":{{"pullRequest":{{{fields}}}}}}}}}"#)
}

fn run(id: i64, attempt: i64, status: &str) -> String {
    format!(
        r#"{{"id":{id},"run_attempt":{attempt},"status":"{status}","conclusion":"success","html_url":"https://example.test/run/{id}/attempt/{attempt}"}}"#
    )
}

fn job(id: usize, name: &str) -> String {
    format!(
        r#"{{"id":{id},"name":"{name}","status":"COMPLETED","conclusion":"success","html_url":"https://example.test/job/{id}"}}"#
    )
}

fn jobs(total: usize, payload: &str) -> String {
    format!(r#"{{"total_count":{total},"jobs":[{payload}]}}"#)
}

fn assert_rest(fixture: &Fixture, index: usize, operation: &str, target: &str) {
    let wire = fixture.wire.borrow();
    let request = &wire.sent[index].1;
    assert_eq!(request.kind, ReadKind::Rest);
    assert_eq!(request.origin.scheme(), "https");
    assert_eq!(request.origin.host(), "rest.example.test");
    assert_eq!(request.operation, operation);
    assert_eq!(request.target, format!("/ghe/api/v3{target}"));
    assert_eq!(
        request.headers(),
        &BTreeMap::from([("accept".into(), "application/json".into())])
    );
    assert!(request.body.is_none());
    assert_eq!(
        request.maximum_response_bytes(),
        (operation == "listWorkflowRunJobs").then_some(LARGE_RESPONSE_BYTES)
    );
}

#[test]
fn selects_associated_fork_runs_and_attempt_jobs_once_per_poll() {
    let mut fixture = Fixture::new();
    let request = selected(REPO, [RUNS, JOBS]).with_workflow_filters(
        BTreeSet::from([" build ".into()]),
        BTreeMap::from([("BUILD".into(), BTreeSet::from([" tésts ".into()]))]),
    );
    let mut poll = fixture.poll([request]);
    fixture.assert_swift_request(0, "notificationPullRequests", 7);
    let first = suite(1, 10, "Build", "Fork/Project");
    let same_run = suite(4, 10, "Build", "Fork/Project");
    let rows = [
        pull(1, &page(&first, 3, Some(r#""suites-next""#))),
        pull(2, &page(&same_run, 1, None)),
    ]
    .join(",");
    fixture.reply(&mut poll, 0, &listing(&rows, 2, None, ""));
    fixture.assert_swift_request(1, "notificationCheckSuites", 8);
    let remaining = [
        suite(2, 11, "Release", REPO),
        suite(3, 10, "Build", "Fork/Project"),
    ]
    .join(",");
    fixture.reply(
        &mut poll,
        1,
        &suite_page("same-head", "same-head", &page(&remaining, 3, None)),
    );
    assert_rest(
        &fixture,
        2,
        "notificationWorkflowRun",
        "/repos/Fork/Project/actions/runs/10",
    );
    fixture.reply(&mut poll, 2, &run(10, 3, "CoMpLeTeD"));
    assert_rest(
        &fixture,
        3,
        "listWorkflowRunJobs",
        "/repos/Fork/Project/actions/runs/10/attempts/3/jobs",
    );
    let mut largest = jobs(2, &job(1, "Lint"));
    largest.push_str(&" ".repeat(LARGE_RESPONSE_BYTES - largest.len()));
    fixture.reply(&mut poll, 3, &largest);
    assert_rest(
        &fixture,
        4,
        "listWorkflowRunJobs",
        "/repos/Fork/Project/actions/runs/10/attempts/3/jobs?page=2",
    );
    fixture.reply(&mut poll, 4, &jobs(2, &job(2, "Te\u{301}sts")));
    let result = fixture.results(&mut poll).pop().unwrap();
    assert_eq!(fixture.sends(), 5);
    assert_eq!(
        result.snapshot.complete_triggers,
        BTreeSet::from([RUNS, JOBS])
    );
    for pr in result.snapshot.pull_requests {
        assert_eq!(pr.workflows.len(), 1);
        let run = &pr.workflows[0];
        assert_eq!(
            (run.id, run.attempt, run.name.as_str(), run.completed),
            (10, 3, "Build", true)
        );
        assert_eq!(run.jobs.len(), 1);
        assert_eq!(
            (
                run.jobs[0].id,
                run.jobs[0].name.as_str(),
                run.jobs[0].completed
            ),
            (2, "Tésts", true)
        );
    }
}

#[test]
fn run_only_uses_authoritative_status_and_rejects_mismatched_run_or_attempt() {
    for (response, complete) in [
        (run(10, 2, "in_progress"), true),
        (run(11, 2, "completed"), false),
        (run(10, 0, "completed"), false),
        (run(10, 2, ""), false),
    ] {
        let mut fixture = Fixture::new();
        let mut poll = fixture.poll([selected(REPO, [RUNS])]);
        let row = pull(1, &page(&suite(1, 10, "Build", REPO), 1, None));
        fixture.reply(&mut poll, 0, &listing(&row, 1, None, ""));
        assert_rest(
            &fixture,
            1,
            "notificationWorkflowRun",
            "/repos/Example/Project/actions/runs/10",
        );
        fixture.reply(&mut poll, 1, &response);
        let result = fixture.results(&mut poll).pop().unwrap();
        assert_eq!(fixture.sends(), 2);
        assert_eq!(
            result.coverage[&Signal::WorkflowRuns],
            if complete {
                Coverage::Complete
            } else {
                Coverage::Partial
            }
        );
        assert!(!result.coverage.contains_key(&Signal::WorkflowJobs));
        if complete {
            let run = &result.snapshot.pull_requests[0].workflows[0];
            assert!(!run.completed);
            assert_eq!(run.attempt, 2);
            assert!(run.jobs.is_empty());
        } else {
            assert!(result.snapshot.pull_requests[0].workflows.is_empty());
        }
    }
}

#[test]
fn a_changed_head_or_invalid_association_only_invalidates_its_pr_discovery() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, [Trigger::PullRequestCreated, RUNS, JOBS])]);
    let suite_1 = suite(1, 10, "Build", REPO);
    let malformed = r#"{"id":"bad","workflowRun":{"resourcePath":"/repos/wrong/actions/jobs/999","workflow":{"name":"Irrelevant"}}}"#;
    let valid = suite(4, 40, "Build", REPO);
    let rows = [
        pull(1, &page(&suite_1, 2, Some(r#""suites-next""#))),
        pull(
            2,
            &page(
                &[suite(2, 20, "Build", REPO), malformed.to_owned()].join(","),
                2,
                None,
            ),
        ),
        pull(3, &page(&valid, 1, None)),
    ]
    .join(",");
    fixture.reply(&mut poll, 0, &listing(&rows, 3, None, ""));
    fixture.assert_swift_request(1, "notificationCheckSuites", 8);
    fixture.reply(
        &mut poll,
        1,
        &suite_page(
            "same-head",
            "different-head",
            &page(&suite(3, 30, "Build", REPO), 2, None),
        ),
    );
    assert_rest(
        &fixture,
        2,
        "notificationWorkflowRun",
        "/repos/Example/Project/actions/runs/40",
    );
    fixture.reply(&mut poll, 2, &run(40, 1, "completed"));
    fixture.reply(&mut poll, 3, &jobs(0, ""));
    let result = fixture.results(&mut poll).pop().unwrap();
    assert_eq!(fixture.sends(), 4);
    assert_eq!(
        result.snapshot.complete_triggers,
        BTreeSet::from([Trigger::PullRequestCreated])
    );
    assert_eq!(result.coverage[&Signal::WorkflowRuns], Coverage::Partial);
    assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Partial);
    assert!(result.snapshot.pull_requests[0].workflows.is_empty());
    assert!(result.snapshot.pull_requests[1].workflows.is_empty());
    assert_eq!(result.snapshot.pull_requests[2].workflows[0].id, 40);
}

#[test]
fn attempt_jobs_match_swift_default_page_targets_for_31_100_and_101_jobs() {
    for (total, pages) in [(31, 2), (100, 4), (101, 4)] {
        let mut fixture = Fixture::new();
        let mut poll = fixture.poll([selected(REPO, [JOBS])]);
        let row = pull(1, &page(&suite(1, 10, "Build", REPO), 1, None));
        fixture.reply(&mut poll, 0, &listing(&row, 1, None, ""));
        fixture.reply(&mut poll, 1, &run(10, 3, "in_progress"));
        for page in 1..=pages {
            let base = "/repos/Example/Project/actions/runs/10/attempts/3/jobs";
            let target = if page == 1 {
                base.to_owned()
            } else {
                format!("{base}?page={page}")
            };
            assert_rest(&fixture, page + 1, "listWorkflowRunJobs", &target);
            let payload = ((page - 1) * 30 + 1..=(page * 30).min(total))
                .map(|id| job(id, "Tests"))
                .collect::<Vec<_>>()
                .join(",");
            fixture.reply(&mut poll, page + 1, &jobs(total, &payload));
        }
        let result = fixture.results(&mut poll).pop().unwrap();
        assert_eq!(fixture.sends(), pages + 2);
        assert_eq!(result.snapshot.complete_triggers, BTreeSet::from([JOBS]));
        assert!(!result.coverage.contains_key(&Signal::WorkflowRuns));
        assert_eq!(
            result.snapshot.pull_requests[0].workflows[0].jobs.len(),
            total
        );
    }
}

#[test]
fn job_omissions_duplicates_count_drift_and_denial_leave_run_coverage_complete() {
    let missing_total = format!(r#"{{"jobs":[{}]}}"#, job(1, "Tests"));
    let first = jobs(2, &job(1, "Tests"));
    let duplicate = jobs(2, &job(1, "Tests"));
    let drift = jobs(1, &job(2, "Tests"));
    let empty = jobs(2, "");
    let controls = [
        (missing_total.as_str(), None),
        (first.as_str(), Some((200, duplicate.as_str()))),
        (first.as_str(), Some((200, drift.as_str()))),
        (first.as_str(), Some((200, empty.as_str()))),
        (first.as_str(), Some((403, "{}"))),
    ];
    for (first, last) in controls {
        let mut fixture = Fixture::new();
        let mut poll = fixture.poll([selected(REPO, [RUNS, JOBS])]);
        fixture.reply(
            &mut poll,
            0,
            &listing(
                &pull(1, &page(&suite(1, 10, "Build", REPO), 1, None)),
                1,
                None,
                "",
            ),
        );
        fixture.reply(&mut poll, 1, &run(10, 2, "completed"));
        fixture.reply(&mut poll, 2, first);
        if let Some((status, body)) = last {
            fixture.reply_status(&mut poll, 3, status, body);
        }
        let result = fixture.results(&mut poll).pop().unwrap();
        assert_eq!(result.coverage[&Signal::WorkflowRuns], Coverage::Complete);
        assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Partial);
        assert_eq!(result.snapshot.complete_triggers, BTreeSet::from([RUNS]));
        assert!(
            result.snapshot.pull_requests[0].workflows[0]
                .jobs
                .is_empty()
        );
        assert_eq!(fixture.sends(), if last.is_some() { 4 } else { 3 });
    }
}

#[test]
fn request_caps_leave_unread_actions_partial_and_keep_cached_runs_available() {
    let mut fixture = Fixture::new();
    let scope = fixture.reads.scope(Partition::Authenticated);
    let bounds = Endpoints {
        maximum_runs_per_repository: 1,
        maximum_pages_per_connection: 1,
        ..endpoints()
    };
    let mut poll = Poll::start(
        bounds,
        scope,
        [selected(REPO, [RUNS, JOBS])],
        &mut fixture.reads,
    )
    .unwrap();
    let first = suite(1, 10, "Build", REPO);
    let rows = [
        pull(
            1,
            &page(
                &[first.clone(), suite(2, 20, "Test", REPO)].join(","),
                2,
                None,
            ),
        ),
        pull(2, &page(&first, 1, None)),
    ]
    .join(",");
    fixture.reply(&mut poll, 0, &listing(&rows, 2, None, ""));
    fixture.reply(&mut poll, 1, &run(10, 2, "completed"));
    fixture.reply(&mut poll, 2, &jobs(2, &job(1, "Tests")));
    let result = fixture.results(&mut poll).pop().unwrap();
    assert_eq!(fixture.sends(), 3);
    assert_eq!(result.coverage[&Signal::WorkflowRuns], Coverage::Partial);
    assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Partial);
    assert!(result.snapshot.complete_triggers.is_empty());
    assert!(
        result
            .snapshot
            .pull_requests
            .iter()
            .all(|pr| pr.workflows.len() == 1 && pr.workflows[0].id == 10)
    );
}

#[test]
fn a_coordinator_throttle_before_job_admission_keeps_the_run_comparable() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, [RUNS, JOBS])]);
    let suite = suite(1, 10, "Build", REPO);
    fixture.reply(
        &mut poll,
        0,
        &listing(&pull(1, &page(&suite, 1, None)), 1, None, ""),
    );

    let scope = fixture.reads.scope(Partition::Authenticated).unwrap();
    let request = ReadRequest::new(
        endpoints().rest_origin,
        "/other",
        "other",
        ReadKind::Rest,
        None,
    );
    fixture.reads.subscribe(scope, request).unwrap();
    let attempt = fixture.wire.borrow().sent[2].0;
    let limit = RateLimit {
        kind: LimitKind::Primary,
        status: 429,
        resource: None,
        retry_at: Duration::from_secs(60),
    };
    let replies = fixture.reads.complete(
        attempt,
        Ok(Response {
            status: 429,
            body: Vec::new(),
            cache: CacheHeaders::default(),
            rate_limit: Some(limit),
        }),
    );
    assert_eq!(replies.len(), 1);
    poll.complete(&mut fixture.reads, &replies[0], &Fields)
        .unwrap();
    fixture.reply(&mut poll, 1, &run(10, 2, "completed"));
    let result = fixture.results(&mut poll).pop().unwrap();
    assert_eq!(fixture.sends(), 3);
    assert_eq!(result.snapshot.complete_triggers, BTreeSet::from([RUNS]));
    assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Partial);
    assert_eq!(result.snapshot.pull_requests[0].workflows[0].attempt, 2);
}

#[test]
fn confirmed_no_checks_can_seed_while_compact_fallback_and_denial_never_replace_actions() {
    let mut fixture = Fixture::new();
    let request = || [selected(REPO, [RUNS, JOBS, Trigger::PullRequestCreated])];
    let mut empty = fixture.poll(request());
    fixture.reply(&mut empty, 0, &listing(&pull(1, "null"), 1, None, ""));
    let result = fixture.results(&mut empty).pop().unwrap();
    assert!(result.snapshot.complete_triggers.contains(&RUNS));
    assert!(result.snapshot.complete_triggers.contains(&JOBS));
    assert!(result.snapshot.pull_requests[0].workflows.is_empty());

    let mut compact = fixture.poll(request());
    fixture.reply(
        &mut compact,
        1,
        &listing("null", 1, None, &nested_error("commits")),
    );
    fixture.assert_swift_request(2, "notificationPullRequests", 0);
    fixture.reply(&mut compact, 2, &listing(&row(1, ""), 1, None, ""));
    let result = fixture.results(&mut compact).pop().unwrap();
    assert_eq!(
        result.snapshot.complete_triggers,
        BTreeSet::from([Trigger::PullRequestCreated])
    );
    assert_eq!(result.coverage[&Signal::WorkflowRuns], Coverage::Partial);
    assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Partial);

    let mut denied = fixture.poll(request());
    fixture.reply_status(&mut denied, 3, 403, "{}");
    let result = fixture.results(&mut denied).pop().unwrap();
    assert!(result.snapshot.complete_triggers.is_empty());
    assert_eq!(result.coverage[&Signal::WorkflowRuns], Coverage::Denied);
    assert_eq!(result.coverage[&Signal::WorkflowJobs], Coverage::Denied);
    assert_eq!(fixture.sends(), 4);
}

#[test]
fn actions_recovery_seeds_first_complete_jobs_quietly_then_compares_new_attempts() {
    let mut fixture = Fixture::new();
    let mut baseline = Baseline::default();
    let generation = Generation {
        account: PEER.session,
        epoch: 1,
    };
    let settings = Subscriptions::new([Settings {
        repository: REPO.into(),
        triggers: BTreeSet::from([RUNS, JOBS]),
        ..Settings::default()
    }]);
    assert!(baseline.configure(generation, settings, &BTreeSet::new()));
    let row = pull(1, &page(&suite(1, 10, "Build", REPO), 1, None));
    let listing = listing(&row, 1, None, "");
    let completed = jobs(1, &job(1, "Tests"));
    let cycles = [
        (1, "in_progress", r#"{"jobs":[]}"#, vec![]),
        (
            1,
            "completed",
            completed.as_str(),
            vec!["example/project#1:workflow:10:attempt:1:completed:success"],
        ),
        (
            2,
            "completed",
            completed.as_str(),
            vec![
                "example/project#1:workflow:10:attempt:2:completed:success",
                "example/project#1:workflow:10:attempt:2:job:1:completed:success",
            ],
        ),
    ];
    for (cycle, (attempt, status, jobs, expected)) in cycles.into_iter().enumerate() {
        let mut poll = fixture.poll([selected(REPO, [RUNS, JOBS])]);
        fixture.reply(&mut poll, cycle * 3, &listing);
        fixture.reply(&mut poll, cycle * 3 + 1, &run(10, attempt, status));
        fixture.reply(&mut poll, cycle * 3 + 2, jobs);
        let snapshot = fixture.results(&mut poll).pop().unwrap().snapshot;
        let events = baseline.evaluate(generation, &[snapshot]).unwrap();
        assert_eq!(
            events.iter().map(|event| event.id()).collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(fixture.sends(), 9);
}

#[test]
fn comments_and_actions_are_resolved_in_pr_order() {
    let mut fixture = Fixture::new();
    let mut poll = fixture.poll([selected(REPO, [Trigger::NewUnresolvedReviewComment, RUNS])]);
    let author = r#"{"login":"reviewer"}"#;
    let comments = page(&comment(1, author, "First"), 2, Some(r#""reply-next""#));
    let threads = page(&thread("thread/1", "", &comments), 1, None);
    let rows = [1, 2].map(|index| {
        let fields = head_only(
            "same-head",
            "same-head",
            &page(&suite(index, index * 10, "Build", REPO), 1, None),
        );
        row(index, &format!(r#", {fields},"reviewThreads":{threads}"#))
    });
    fixture.reply(&mut poll, 0, &listing(&rows.join(","), 2, None, ""));
    let reply = thread("thread/1", "", &page(&comment(2, author, "Reply"), 2, None));
    let reply = format!(r#"{{"data":{{"node":{reply}}}}}"#);
    fixture.assert_swift_request(1, "notificationReviewComments", 6);
    fixture.reply(&mut poll, 1, &reply);
    assert_rest(
        &fixture,
        2,
        "notificationWorkflowRun",
        "/repos/Example/Project/actions/runs/10",
    );
    fixture.reply(&mut poll, 2, &run(10, 1, "completed"));
    fixture.assert_swift_request(3, "notificationReviewComments", 6);
    fixture.reply(&mut poll, 3, &reply);
    assert_rest(
        &fixture,
        4,
        "notificationWorkflowRun",
        "/repos/Example/Project/actions/runs/20",
    );
    fixture.reply(&mut poll, 4, &run(20, 1, "completed"));
    let result = fixture.results(&mut poll).pop().unwrap();
    assert_eq!(
        result.snapshot.complete_triggers,
        BTreeSet::from([Trigger::NewUnresolvedReviewComment, RUNS])
    );
    assert_eq!(fixture.sends(), 5);
}

#[test]
fn cancelling_and_retiring_held_action_pages_stop_continuations_and_publication() {
    for retire in [false, true] {
        let mut fixture = Fixture::new();
        let mut poll = fixture.poll([selected(REPO, [RUNS, JOBS])]);
        fixture.reply(
            &mut poll,
            0,
            &listing(
                &pull(1, &page(&suite(1, 10, "Build", REPO), 1, None)),
                1,
                None,
                "",
            ),
        );
        fixture.reply(&mut poll, 1, &run(10, 2, "completed"));
        let replies = fixture.complete(2, 200, &jobs(2, &job(1, "Tests")));
        assert_eq!(replies.len(), 1);
        let expected = if retire {
            fixture
                .reads
                .install_credentials(CredentialScope {
                    lease: LeaseId(2),
                    ..PEER
                })
                .unwrap();
            Err(ReadError::Cancelled)
        } else {
            poll.cancel(&mut fixture.reads);
            Ok(())
        };
        assert_eq!(
            poll.complete(&mut fixture.reads, &replies[0], &Fields),
            expected
        );
        assert!(poll.take_results(&mut fixture.reads).unwrap().is_none());
        assert_eq!(fixture.sends(), 3);
    }
}
