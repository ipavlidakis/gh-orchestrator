use gh_rust_github_core::actions_writes::*;
use gh_rust_github_core::dashboard::{
    DashboardAddress, DashboardCategory, DashboardGeneration, DashboardReference,
};
use gh_rust_github_core::dashboard_details::attempts::{
    ActionsOrigin, ActionsReadError, ActionsRunDetails, ViewerActionsOrigin,
};
use gh_rust_github_core::reads::*;
use std::time::{Duration, SystemTime};

const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const GENERATION: DashboardGeneration = DashboardGeneration {
    account: SessionIdentity(10),
    configuration: 20,
    epoch: 1,
};
const RUN: i64 = 99;
const JOB: i64 = 50;
const ATTEMPT: i64 = 3;
const COMMAND: u128 = 41;

#[test]
fn original_job_rechecks_exact_attempt_and_permission_before_one_post() {
    let mut fixture = Fixture::new();
    let target = fixture.job();
    let post = fixture.ready_to_post(COMMAND, target.clone());
    assert_eq!(
        fixture
            .send(&post, accepted(201))
            .write()
            .unwrap()
            .invalidate(&mut fixture.reads)
            .len(),
        0
    );
    assert!(matches!(
        fixture.confirm(COMMAND, &target),
        Confirmation::Confirmed(true)
    ));
    assert_eq!(
        fixture
            .writes
            .start(&fixture.authority, COMMAND, target)
            .unwrap_err(),
        RetryError::AlreadySubmitted
    );
    assert_eq!(
        fixture.trace,
        [
            "GET /repos/Fixture/Project/actions/runs/99",
            "GET /repos/Fixture/Project/actions/runs/99/attempts/3/jobs",
            "QUERY Fixture/Project#1 confirmActionsRetryAccess",
            "GET /repos/Fixture/Project/actions/runs/99 uncached",
            "POST /repos/Fixture/Project/actions/jobs/50/rerun",
        ]
    );
}

#[test]
fn failed_jobs_authorizes_again_from_both_original_selection_types() {
    let mut fixture = Fixture::new();
    for (command, selection) in [(COMMAND, 11), (COMMAND + 1, 12)] {
        let target = fixture.failed(selection);
        let post = fixture.ready_to_post(command, target.clone());
        assert!(fixture.send(&post, accepted(201)).write().is_ok());
        assert!(matches!(
            fixture.confirm(command, &target),
            Confirmation::Confirmed(true)
        ));
    }
    let wire = [
        "QUERY Fixture/Project#1 confirmActionsRetryAccess",
        "GET /repos/Fixture/Project/actions/runs/99 uncached",
        "POST /repos/Fixture/Project/actions/runs/99/rerun-failed-jobs",
    ];
    assert_eq!(fixture.trace[..3], wire);
    assert_eq!(fixture.trace[3..], wire);
}

#[test]
fn upstream_acceptance_survives_lost_ipc_reply_without_any_readback() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(12);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    let accepted = fixture.send(&post, accepted(201)).write().unwrap();
    accepted.invalidate(&mut fixture.reads);
    fixture.reconnect();
    assert!(matches!(
        fixture.confirm(COMMAND, &target),
        Confirmation::Confirmed(true)
    ));
    assert!(matches!(
        fixture.confirm(COMMAND, &fixture.failed(11)),
        Confirmation::Confirmed(false)
    ));
    assert!(matches!(
        fixture.confirm(COMMAND + 1, &target),
        Confirmation::Confirmed(false)
    ));
    let mut replacement = ActionsWrites::default();
    assert!(matches!(
        replacement.confirm(&fixture.authority, COMMAND, &target),
        Ok(Confirmation::Confirmed(false))
    ));
    assert_eq!(fixture.trace.len(), 3);
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn lost_upstream_reply_keeps_uncertainty_after_one_uncached_read_of_newer_attempt() {
    for dashboard in [true, false] {
        let mut fixture = Fixture::new();
        let target = if dashboard {
            fixture.job()
        } else {
            fixture.failed(12)
        };
        let post = fixture.ready_to_post(COMMAND, target.clone());
        assert_eq!(
            fixture
                .send(
                    &post,
                    RetryEffectResponse::Post(Err(ReadError::Transport(TransportFailure)))
                )
                .write()
                .unwrap_err(),
            RetryError::Uncertain { command: COMMAND }
        );
        assert!(matches!(
            fixture.confirm(COMMAND, &fixture.failed(11)),
            Confirmation::Confirmed(false)
        ));
        fixture.reconnect();
        let observation = fixture.observe(COMMAND, &target);
        assert_eq!(
            observation.request(),
            RetryEffectRequest::GetRun {
                id: RUN,
                mode: RunRead::Confirmation
            }
        );
        assert_eq!(
            fixture
                .send(&observation, run_at(ATTEMPT + 1, HEAD))
                .confirmation(),
            Ok(false)
        );
        assert!(matches!(
            fixture.confirm(COMMAND, &target),
            Confirmation::Confirmed(false)
        ));
        assert_eq!(
            fixture.trace.last().unwrap(),
            "GET /repos/Fixture/Project/actions/runs/99 uncached"
        );
        assert_eq!(fixture.trace.len(), if dashboard { 6 } else { 4 });
        assert_eq!(fixture.posts(), 1);
        assert_eq!(
            fixture
                .writes
                .start(&fixture.authority, COMMAND, target)
                .unwrap_err(),
            RetryError::AlreadySubmitted
        );
    }
}

#[test]
fn observation_allows_only_the_original_head_and_does_not_retry_on_failure() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(12);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    assert_eq!(
        fixture.send(&post, accepted(503)).write().unwrap_err(),
        RetryError::Uncertain { command: COMMAND }
    );
    let observation = fixture.observe(COMMAND, &target);
    assert!(matches!(
        fixture.confirm(COMMAND, &target),
        Confirmation::Confirmed(false)
    ));
    assert_eq!(
        fixture
            .send(&observation, run_at(ATTEMPT + 1, OTHER_HEAD))
            .confirmation(),
        Err(RetryError::RunChanged)
    );
    assert!(matches!(
        fixture.confirm(COMMAND, &target),
        Confirmation::Confirmed(false)
    ));
    assert_eq!(fixture.trace.len(), 4);
}

#[test]
fn observation_can_race_with_the_real_post_receipt() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(11);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    fixture.admit(&post);
    assert_eq!(
        fixture.writes.admit(&fixture.authority, post.id()),
        Err(RetryError::AlreadySubmitted)
    );
    let observation = fixture.observe(COMMAND, &target);
    fixture.admit(&observation);
    assert!(fixture.complete(&post, accepted(201)).write().is_ok());
    assert_eq!(
        fixture
            .complete(&observation, run_at(ATTEMPT + 1, HEAD))
            .confirmation(),
        Ok(true)
    );
    assert!(
        fixture
            .writes
            .complete(&fixture.authority, post.id(), accepted(201), now())
            .is_none()
    );
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn a_submitted_post_on_a_replaced_lease_cannot_accept_a_late_success() {
    let mut fixture = Fixture::new();
    let target = fixture.job();
    let post = fixture.ready_to_post(COMMAND, target.clone());
    fixture.admit(&post);
    assert_eq!(
        fixture
            .writes
            .mark_post_started(&fixture.authority, post.id()),
        Err(RetryError::AlreadySubmitted)
    );
    fixture.reconnect();
    assert_eq!(
        fixture.complete(&post, accepted(201)).write().unwrap_err(),
        RetryError::Uncertain { command: COMMAND }
    );
    fixture.assert_one_unconfirmed_observation(&target);
}

#[test]
fn transport_cancellation_after_post_start_preserves_command_uncertainty() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(12);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    assert_eq!(
        fixture
            .send(&post, RetryEffectResponse::Post(Err(ReadError::Cancelled)))
            .write()
            .unwrap_err(),
        RetryError::Uncertain { command: COMMAND }
    );
    fixture.assert_one_unconfirmed_observation(&target);
}

#[test]
fn cancelled_admission_without_an_actual_post_start_is_definite() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(11);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    assert_eq!(
        fixture
            .writes
            .mark_post_started(&fixture.authority, post.id()),
        Err(RetryError::Cancelled)
    );
    fixture.writes.admit(&fixture.authority, post.id()).unwrap();
    fixture.reconnect();
    assert_eq!(
        fixture
            .writes
            .mark_post_started(&fixture.authority, post.id()),
        Err(RetryError::ChangedSession)
    );
    assert_eq!(
        fixture
            .writes
            .abandon(post.id())
            .unwrap()
            .write()
            .unwrap_err(),
        RetryError::Cancelled
    );
    assert!(
        fixture
            .writes
            .complete(&fixture.authority, post.id(), accepted(201), now())
            .is_none()
    );
    assert_eq!(fixture.posts(), 0);
    assert_eq!(
        fixture
            .writes
            .start(&fixture.authority, COMMAND, target)
            .unwrap_err(),
        RetryError::AlreadySubmitted
    );
}

#[test]
fn retiring_a_sent_post_returns_uncertainty_and_drops_its_late_reply() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(12);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    fixture.admit(&post);
    let mut retired = fixture.writes.retire(|generation| generation == GENERATION);
    assert_eq!(retired.len(), 1);
    let (id, terminal) = retired.pop().unwrap();
    assert_eq!(id, post.id());
    assert_eq!(
        terminal.write().unwrap_err(),
        RetryError::Uncertain { command: COMMAND }
    );
    assert!(
        fixture
            .writes
            .complete(&fixture.authority, post.id(), accepted(201), now())
            .is_none()
    );
    fixture.authority.active = false;
    assert!(matches!(
        fixture.writes.confirm(&fixture.authority, COMMAND, &target),
        Err(RetryError::ExpiredReference)
    ));
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn stale_job_attempt_and_current_run_stop_before_mutation() {
    let mut fixture = Fixture::new();
    let job = fixture.job();
    let initial = fixture.begin(COMMAND, job.clone());
    let jobs = fixture.send(&initial, run_at(ATTEMPT, HEAD)).effect();
    assert_eq!(
        jobs.request(),
        RetryEffectRequest::CheckOriginalJob {
            run_id: RUN,
            attempt: ATTEMPT,
            job_id: JOB
        }
    );
    assert_eq!(
        fixture
            .send(&jobs, RetryEffectResponse::OriginalJob(Ok(false)))
            .write()
            .unwrap_err(),
        RetryError::RunChanged
    );

    let initial = fixture.begin(COMMAND + 1, job);
    let jobs = fixture.send(&initial, run_at(ATTEMPT, HEAD)).effect();
    let permission = fixture
        .send(&jobs, RetryEffectResponse::OriginalJob(Ok(true)))
        .effect();
    let current = fixture.send(&permission, access(HEAD, "WRITE")).effect();
    assert_eq!(
        fixture
            .send(&current, run_at(ATTEMPT + 1, HEAD))
            .write()
            .unwrap_err(),
        RetryError::RunChanged
    );

    let failed = fixture.failed(12);
    let permission = fixture.begin(COMMAND + 2, failed);
    let current = fixture.send(&permission, access(HEAD, "WRITE")).effect();
    assert_eq!(
        fixture
            .send(&current, run_at(ATTEMPT + 1, HEAD))
            .write()
            .unwrap_err(),
        RetryError::RunChanged
    );
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn display_permission_never_overrides_fresh_access_and_head() {
    let mut fixture = Fixture::new();
    let failed = fixture.failed(11);
    let permission = fixture.begin(COMMAND, failed.clone());
    assert_eq!(
        fixture
            .send(&permission, access(HEAD, "TRIAGE"))
            .write()
            .unwrap_err(),
        RetryError::RetryNotPermitted
    );
    let permission = fixture.begin(COMMAND + 1, failed);
    assert_eq!(
        fixture
            .send(&permission, access(OTHER_HEAD, "ADMIN"))
            .write()
            .unwrap_err(),
        RetryError::ChangedHead
    );
    assert_eq!(fixture.trace.len(), 2);
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn attempt_age_active_and_incomplete_jobs_stop_the_preflight() {
    let mut fixture = Fixture::new();
    let failed = fixture.failed(11);
    let job = fixture.job();
    let mut run = run_data(ATTEMPT, HEAD);
    run.details.created_at = now() - Duration::from_secs(31 * 24 * 60 * 60);
    let permission = fixture.begin(COMMAND, failed.clone());
    let current = fixture.send(&permission, access(HEAD, "ADMIN")).effect();
    assert_eq!(
        fixture
            .send(&current, RetryEffectResponse::Run(Ok(run)))
            .write()
            .unwrap_err(),
        RetryError::RetryLimitReached
    );
    let initial = fixture.begin(COMMAND + 1, job.clone());
    assert_eq!(
        fixture
            .send(&initial, run_at(51, HEAD))
            .write()
            .unwrap_err(),
        RetryError::RetryLimitReached
    );

    let permission = fixture.begin(COMMAND + 2, failed);
    let current = fixture.send(&permission, access(HEAD, "MAINTAIN")).effect();
    let mut run = run_data(ATTEMPT, HEAD);
    run.details.status = "in_progress".into();
    assert_eq!(
        fixture
            .send(&current, RetryEffectResponse::Run(Ok(run)))
            .write()
            .unwrap_err(),
        RetryError::RunChanged
    );

    let initial = fixture.begin(COMMAND + 3, job);
    let jobs = fixture.send(&initial, run_at(ATTEMPT, HEAD)).effect();
    let failure = RetryEffectResponse::OriginalJob(Err(ActionsReadError::IncompleteAttemptJobs));
    assert_eq!(
        fixture.send(&jobs, failure).write().unwrap_err(),
        RetryError::Read(ActionsReadError::IncompleteAttemptJobs)
    );
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn retired_or_replaced_lease_cannot_admit_or_continue() {
    let mut fixture = Fixture::new();
    let target = fixture.failed(11);
    let post = fixture.ready_to_post(COMMAND, target.clone());
    assert!(
        fixture
            .writes
            .complete(&fixture.authority, post.id(), accepted(201), now())
            .is_none()
    );
    fixture.reconnect();
    assert_eq!(
        fixture.writes.admit(&fixture.authority, post.id()),
        Err(RetryError::ChangedSession)
    );
    assert_eq!(
        fixture
            .writes
            .abandon(post.id())
            .unwrap()
            .write()
            .unwrap_err(),
        RetryError::Cancelled
    );

    let permission = fixture.begin(COMMAND + 1, target.clone());
    fixture.admit(&permission);
    fixture.reconnect();
    assert_eq!(
        fixture
            .complete(&permission, access(HEAD, "WRITE"))
            .write()
            .unwrap_err(),
        RetryError::ChangedSession
    );

    let permission = fixture.begin(COMMAND + 2, target.clone());
    fixture.admit(&permission);
    let mut retired = fixture.writes.retire(|generation| generation == GENERATION);
    assert_eq!(retired.len(), 1);
    let (id, terminal) = retired.pop().unwrap();
    assert_eq!(id, permission.id());
    assert_eq!(terminal.write().unwrap_err(), RetryError::Cancelled);
    assert!(
        fixture
            .writes
            .complete(
                &fixture.authority,
                permission.id(),
                access(HEAD, "WRITE"),
                now()
            )
            .is_none()
    );
    fixture.authority.active = false;
    assert!(matches!(
        fixture
            .writes
            .confirm(&fixture.authority, COMMAND + 1, &target),
        Err(RetryError::ExpiredReference)
    ));
    assert_eq!(fixture.posts(), 0);
}

#[test]
fn forged_dashboard_reference_and_foreign_diagnostics_address_admit_zero_http() {
    let mut fixture = Fixture::new();
    let mut job = fixture.job();
    if let RetryTarget::DashboardJob { reference, .. } = &mut job {
        reference.head = OTHER_HEAD.into();
    }
    assert_eq!(
        fixture
            .writes
            .start(&fixture.authority, COMMAND, job)
            .unwrap_err(),
        RetryError::ExpiredReference
    );
    let mut failed = fixture.failed(11);
    if let RetryTarget::FailedJobs { address, .. } = &mut failed {
        address.number += 1;
    }
    assert_eq!(
        fixture
            .writes
            .start(&fixture.authority, COMMAND + 1, failed)
            .unwrap_err(),
        RetryError::ExpiredReference
    );
    assert!(fixture.trace.is_empty());
}

#[test]
fn overlaps_are_rejected_across_dashboard_and_viewer_and_receipt_eviction_cannot_replay() {
    let mut fixture = Fixture::new();
    let job = fixture.job();
    let post = fixture.ready_to_post(COMMAND, job.clone());
    assert_eq!(
        fixture
            .writes
            .start(
                &fixture.authority,
                COMMAND + 1,
                fixture.authority.failed(12)
            )
            .unwrap_err(),
        RetryError::RetryInProgress
    );
    assert!(fixture.send(&post, accepted(201)).write().is_ok());
    for command in 100..229 {
        let mut invalid = fixture.job();
        if let RetryTarget::DashboardJob { job_id, .. } = &mut invalid {
            *job_id = 0;
        }
        assert_eq!(
            fixture
                .writes
                .start(&fixture.authority, command, invalid)
                .unwrap_err(),
            RetryError::UnsupportedCheck
        );
    }
    assert!(matches!(
        fixture.confirm(COMMAND, &job),
        Confirmation::Confirmed(false)
    ));
    assert_eq!(
        fixture
            .writes
            .start(&fixture.authority, COMMAND, job)
            .unwrap_err(),
        RetryError::AlreadySubmitted
    );
    assert_eq!(fixture.posts(), 1);
}

#[test]
fn post_failures_retain_swift_route_specific_status_and_throttle_types() {
    let limit = RateLimit {
        kind: LimitKind::Secondary,
        status: 403,
        resource: None,
        retry_at: Duration::from_secs(9),
    };
    for (dashboard, status, expected) in [
        (true, Ok(403), RetryError::PostStatus(403)),
        (true, Ok(401), RetryError::SignedOut),
        (false, Ok(403), RetryError::RetryNotPermitted),
        (false, Ok(200), RetryError::Uncertain { command: COMMAND }),
        (
            false,
            Err(ReadError::RateLimited(limit.clone())),
            RetryError::RateLimited(limit),
        ),
    ] {
        let mut fixture = Fixture::new();
        let target = if dashboard {
            fixture.job()
        } else {
            fixture.failed(12)
        };
        let post = fixture.ready_to_post(COMMAND, target);
        assert_eq!(
            fixture
                .send(&post, RetryEffectResponse::Post(status))
                .write()
                .unwrap_err(),
            expected
        );
        assert_eq!(fixture.posts(), 1);
    }
}

#[test]
fn accepted_invalidation_spares_unrelated_reads_and_partitions() {
    let mut fixture = Fixture::new();
    let target = fixture.job();
    let post = fixture.ready_to_post(COMMAND, target);
    let scope = fixture.authority.scope;
    let anonymous = fixture.reads.scope(Partition::Anonymous).unwrap();
    let queries = [
        ("pullRequestChecks", "FIXTURE", "PROJECT", 1, true),
        ("dashboardChecksFallback", "Fixture", "Project", 1, true),
        ("pullRequestChecks", "Fixture", "Project", 2, false),
        ("pullRequestChecks", "Elsewhere", "Project", 1, false),
        ("dashboardReviewComments", "Fixture", "Project", 1, false),
    ];
    let mut expected = Vec::new();
    for (operation, owner, name, number, matches) in queries {
        let body =
            format!(r#"{{"variables":{{"owner":"{owner}","name":"{name}","number":{number}}}}}"#);
        let request = ReadRequest::new(
            Origin::new("https", "api.example.test", None),
            "/graphql",
            operation,
            ReadKind::GraphQl,
            Some(body.into_bytes()),
        );
        let subscription = fixture.reads.subscribe(scope, request).unwrap();
        if matches {
            expected.push(subscription);
        }
    }
    let routes = [
        (
            "dashboardCheckRuns",
            format!("commits/{HEAD}/check-runs?per_page=1"),
            true,
        ),
        (
            "dashboardCommitStatuses",
            format!("commits/{HEAD}/status"),
            true,
        ),
        (
            "dashboardCheckRuns",
            format!("commits/{OTHER_HEAD}/check-runs"),
            false,
        ),
        (
            "listWorkflowRunJobs",
            "actions/runs/99/jobs?page=2".into(),
            true,
        ),
        ("listWorkflowRunJobs", "actions/runs/98/jobs".into(), false),
        ("actionsCheckRun", "actions/runs/99".into(), true),
        (
            "dashboardWorkflowRuns",
            format!("actions/runs?per_page=100&head_sha={HEAD}"),
            true,
        ),
        (
            "dashboardWorkflowRuns",
            format!("actions/runs?head_sha={OTHER_HEAD}"),
            false,
        ),
        ("actionsCheckJob", "actions/jobs/50".into(), false),
    ];
    for (operation, suffix, matches) in routes {
        let request = ReadRequest::new(
            Origin::new("https", "api.example.test", None),
            format!("/api/v3/repos/Fixture/Project/{suffix}"),
            operation,
            ReadKind::Rest,
            None,
        );
        let subscription = fixture.reads.subscribe(scope, request.clone()).unwrap();
        fixture.reads.subscribe(anonymous, request).unwrap();
        if matches {
            expected.push(subscription);
        }
    }
    let accepted = fixture.send(&post, accepted(201)).write().unwrap();
    let cancelled = accepted.invalidate(&mut fixture.reads);
    assert_eq!(cancelled.len(), expected.len());
    for result in cancelled {
        assert!(expected.contains(&result.subscription));
        assert_eq!(result.result, Err(ReadError::Cancelled));
    }
}

struct Fixture {
    writes: ActionsWrites,
    authority: Authority,
    reads: ReadCoordinator<FixtureClock, FixtureReads>,
    trace: Vec<String>,
}

impl Fixture {
    fn new() -> Self {
        let mut reads = ReadCoordinator::new(FixtureClock, FixtureReads, ReadPolicy::STANDARD);
        reads
            .install_credentials(CredentialScope {
                session: GENERATION.account,
                lease: LeaseId(1),
            })
            .unwrap();
        let authority = Authority {
            scope: reads.scope(Partition::Authenticated).unwrap(),
            reference: DashboardReference {
                incarnation: 7,
                generation: GENERATION,
                category: DashboardCategory::Observed,
                id: 8,
                address: DashboardAddress {
                    owner: "Fixture".into(),
                    repository: "Project".into(),
                    number: 1,
                },
                head: HEAD.into(),
            },
            active: true,
        };
        Self {
            writes: ActionsWrites::default(),
            authority,
            reads,
            trace: Vec::new(),
        }
    }

    fn job(&self) -> RetryTarget {
        RetryTarget::DashboardJob {
            reference: self.authority.reference.clone(),
            run_id: RUN,
            job_id: JOB,
        }
    }

    fn failed(&self, selection: u128) -> RetryTarget {
        self.authority.failed(selection)
    }

    fn begin(&mut self, command: u128, target: RetryTarget) -> RetryEffect {
        self.writes.start(&self.authority, command, target).unwrap()
    }

    fn confirm(&mut self, command: u128, target: &RetryTarget) -> Confirmation {
        self.writes
            .confirm(&self.authority, command, target)
            .unwrap()
    }

    fn observe(&mut self, command: u128, target: &RetryTarget) -> RetryEffect {
        match self.confirm(command, target) {
            Confirmation::Read(effect) => effect,
            other => panic!("expected a confirmation read, received {other:?}"),
        }
    }

    fn assert_one_unconfirmed_observation(&mut self, target: &RetryTarget) {
        let observation = self.observe(COMMAND, target);
        assert_eq!(
            observation.request(),
            RetryEffectRequest::GetRun {
                id: RUN,
                mode: RunRead::Confirmation
            }
        );
        assert_eq!(
            self.send(&observation, run_at(ATTEMPT + 1, HEAD))
                .confirmation(),
            Ok(false)
        );
        assert!(matches!(
            self.confirm(COMMAND, target),
            Confirmation::Confirmed(false)
        ));
        assert_eq!(
            self.writes
                .start(&self.authority, COMMAND, target.clone())
                .unwrap_err(),
            RetryError::AlreadySubmitted
        );
        assert_eq!(
            self.trace.last().unwrap(),
            "GET /repos/Fixture/Project/actions/runs/99 uncached"
        );
        assert_eq!(self.posts(), 1);
    }

    fn ready_to_post(&mut self, command: u128, target: RetryTarget) -> RetryEffect {
        let dashboard = matches!(&target, RetryTarget::DashboardJob { .. });
        let initial = self.begin(command, target);
        let access_effect = if dashboard {
            let jobs = self.send(&initial, run_at(ATTEMPT, HEAD)).effect();
            self.send(&jobs, RetryEffectResponse::OriginalJob(Ok(true)))
                .effect()
        } else {
            initial
        };
        let current = self.send(&access_effect, access(HEAD, "MAINTAIN")).effect();
        assert_eq!(
            current.request(),
            RetryEffectRequest::GetRun {
                id: RUN,
                mode: RunRead::Current
            }
        );
        let effect = self.send(&current, run_at(ATTEMPT, HEAD)).effect();
        assert!(matches!(effect.request(), RetryEffectRequest::Post(_)));
        effect
    }

    fn send(&mut self, effect: &RetryEffect, response: RetryEffectResponse) -> RetryProgress {
        self.admit(effect);
        self.complete(effect, response)
    }

    fn admit(&mut self, effect: &RetryEffect) {
        self.writes.admit(&self.authority, effect.id()).unwrap();
        assert_eq!(effect.scope(), self.authority.scope);
        let address = effect.address();
        let wire = match effect.request() {
            RetryEffectRequest::GetRun { mode, .. } => format!(
                "GET {}{}",
                effect.rest_path().unwrap(),
                if mode.is_uncached() { " uncached" } else { "" }
            ),
            RetryEffectRequest::CheckOriginalJob {
                run_id, attempt, ..
            } => format!(
                "GET /repos/{}/{}/actions/runs/{run_id}/attempts/{attempt}/jobs",
                address.owner, address.repository
            ),
            RetryEffectRequest::RefreshAccess => format!(
                "QUERY {}/{}#{} confirmActionsRetryAccess",
                address.owner, address.repository, address.number
            ),
            RetryEffectRequest::Post(_) => {
                self.writes
                    .mark_post_started(&self.authority, effect.id())
                    .unwrap();
                format!("POST {}", effect.rest_path().unwrap())
            }
        };
        self.trace.push(wire);
    }

    fn complete(&mut self, effect: &RetryEffect, response: RetryEffectResponse) -> RetryProgress {
        self.writes
            .complete(&self.authority, effect.id(), response, now())
            .unwrap()
    }

    fn reconnect(&mut self) {
        let lease = self.authority.scope.lease().unwrap().0 + 1;
        self.reads
            .install_credentials(CredentialScope {
                session: GENERATION.account,
                lease: LeaseId(lease),
            })
            .unwrap();
        self.authority.scope = self.reads.scope(Partition::Authenticated).unwrap();
    }

    fn posts(&self) -> usize {
        self.trace
            .iter()
            .filter(|request| request.starts_with("POST "))
            .count()
    }
}

struct Authority {
    scope: ReadScope,
    reference: DashboardReference,
    active: bool,
}

impl Authority {
    fn failed(&self, selection: u128) -> RetryTarget {
        RetryTarget::FailedJobs {
            selection,
            address: self.reference.address.clone(),
        }
    }
}

impl RetryAuthority for Authority {
    fn resolve(&self, target: &RetryTarget) -> Result<ResolvedRetry, RetryError> {
        if !self.active {
            return Err(RetryError::ExpiredReference);
        }
        let (origin, displayed_run) = match target {
            RetryTarget::DashboardJob { reference, .. } if reference == &self.reference => {
                (ActionsOrigin::Dashboard(self.reference.clone()), None)
            }
            RetryTarget::FailedJobs { selection, address }
                if address == &self.reference.address =>
            {
                let origin = match selection {
                    11 => ActionsOrigin::Dashboard(self.reference.clone()),
                    12 => ActionsOrigin::Viewer(ViewerActionsOrigin {
                        incarnation: self.reference.incarnation,
                        generation: GENERATION,
                        id: 9,
                        address: address.clone(),
                        head: HEAD.into(),
                        base: Some(OTHER_HEAD.into()),
                    }),
                    _ => return Err(RetryError::ExpiredReference),
                };
                (
                    origin,
                    Some(DisplayedRun {
                        id: RUN,
                        attempt: ATTEMPT,
                        failed: true,
                        retry_limit_reached: false,
                        viewer_can_retry: true,
                    }),
                )
            }
            _ => return Err(RetryError::ExpiredReference),
        };
        Ok(ResolvedRetry {
            scope: self.scope,
            origin,
            displayed_run,
        })
    }
}

trait Progress {
    fn effect(self) -> RetryEffect;
    fn write(self) -> Result<RetryAccepted, RetryError>;
    fn confirmation(self) -> Result<bool, RetryError>;
}

impl Progress for RetryProgress {
    fn effect(self) -> RetryEffect {
        if let Self::Effect(effect) = self {
            effect
        } else {
            panic!("expected effect")
        }
    }
    fn write(self) -> Result<RetryAccepted, RetryError> {
        if let Self::Write(result) = self {
            result
        } else {
            panic!("expected write result")
        }
    }
    fn confirmation(self) -> Result<bool, RetryError> {
        if let Self::Confirmation(result) = self {
            result
        } else {
            panic!("expected confirmation result")
        }
    }
}

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_791_590_400)
}

fn access(head: &str, permission: &str) -> RetryEffectResponse {
    RetryEffectResponse::Access(Ok(RetryAccess {
        head: Some(head.into()),
        permission: Some(permission.into()),
    }))
}

fn run_at(attempt: i64, head: &str) -> RetryEffectResponse {
    RetryEffectResponse::Run(Ok(run_data(attempt, head)))
}

fn run_data(attempt: i64, head: &str) -> RetryRun {
    RetryRun {
        head: head.into(),
        details: ActionsRunDetails {
            id: RUN,
            attempt,
            created_at: now(),
            status: "completed".into(),
            conclusion: Some("failure".into()),
            url: None,
        },
    }
}

fn accepted(status: u16) -> RetryEffectResponse {
    RetryEffectResponse::Post(Ok(status))
}

struct FixtureClock;
impl Clock for FixtureClock {
    fn now(&self) -> Duration {
        Duration::ZERO
    }
}

struct FixtureReads;
impl Transport for FixtureReads {
    fn send(&mut self, _: AttemptId, _: ReadScope, _: &ReadRequest, _: Option<&Validator>) {}
    fn cancel(&mut self, _: AttemptId) {}
}
