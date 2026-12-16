#[path = "attempts/logs.rs"]
mod logs;

use super::*;
use gh_rust_github_core::dashboard::DashboardAddress;
use gh_rust_github_core::dashboard_details::attempts::*;

const RUN: &str = "/repos/elsewhere/library/actions/runs/99";
const JOB: &str = "/repos/elsewhere/library/actions/jobs/50";
const ACCESS_BODY: &[u8] = br#"{"query":"query PRViewer($owner: String!, $name: String!, $number: Int!) {\n  repository(owner: $owner, name: $name) { pullRequest(number: $number) { headRefOid repository { viewerPermission } } }\n}","variables":{"name":"library","number":2,"owner":"elsewhere"}}"#;

struct ViewerAuthority(Option<(ViewerActionsOrigin, ReadScope)>);

impl ViewerActionsAuthority for ViewerAuthority {
    fn resolve(&self, origin: &ViewerActionsOrigin) -> Option<ViewerActionsRevision> {
        let (issued, scope) = self.0.as_ref()?;
        (issued == origin).then(|| ViewerActionsRevision {
            scope: *scope,
            head: issued.head.clone(),
        })
    }
}

struct AttemptFixture {
    runtime: Fixture,
    driver: ActionsReads,
    dashboard: ActionsOrigin,
    viewer: ViewerAuthority,
}

impl AttemptFixture {
    fn new() -> Self {
        Self::with_maximum_pages(10)
    }

    fn with_maximum_pages(maximum_job_pages: usize) -> Self {
        let mut runtime = Fixture::new();
        let row = runtime.list(&Corpus::new(), REVIEW);
        let reference = row.reference.unwrap();
        let origin = ViewerActionsOrigin {
            incarnation: reference.incarnation,
            generation: reference.generation,
            id: 100,
            address: reference.address.clone(),
            head: reference.head.clone(),
            base: None,
        };
        let scope = runtime.reads.scope(Partition::Authenticated).unwrap();
        let endpoints = DetailEndpoints {
            rest_origin: runtime.origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: runtime.origin.clone(),
            graphql_target: "/graphql".into(),
            maximum_response_bytes: MAX_BYTES,
            maximum_job_pages,
        };
        Self {
            runtime,
            driver: ActionsReads::new(endpoints),
            dashboard: ActionsOrigin::Dashboard(reference),
            viewer: ViewerAuthority(Some((origin, scope))),
        }
    }

    fn scopes(&self) -> ActionsScopes<'_> {
        ActionsScopes {
            dashboard: DashboardScope {
                catalog: &self.runtime.catalog,
                generation: self.runtime.generation,
            },
            viewer: Some(&self.viewer),
        }
    }

    fn viewer_origin(&self) -> ActionsOrigin {
        ActionsOrigin::Viewer(self.viewer.0.as_ref().unwrap().0.clone())
    }

    fn head(&self) -> &str {
        match &self.dashboard {
            ActionsOrigin::Dashboard(origin) => &origin.head,
            ActionsOrigin::Viewer(_) => unreachable!(),
        }
    }

    fn start(
        &mut self,
        origin: ActionsOrigin,
        read: ActionsRead,
    ) -> Result<ActionsReadId, ActionsReadError> {
        self.driver.start(
            &mut self.runtime.reads,
            ActionsScopes {
                dashboard: DashboardScope {
                    catalog: &self.runtime.catalog,
                    generation: self.runtime.generation,
                },
                viewer: Some(&self.viewer),
            },
            origin,
            read,
        )
    }

    fn graph_access(
        &mut self,
        index: usize,
        operation: &str,
        body: &str,
    ) -> Vec<ActionsReadTerminal> {
        {
            let traffic = self.runtime.traffic.0.borrow();
            let sent = &traffic.sends[index];
            assert_eq!(sent.scope.lease(), Some(CREDENTIALS.lease));
            assert_eq!(sent.request.kind.method(), "POST");
            assert_eq!(sent.request.operation, operation);
            assert_eq!(sent.request.target, "/graphql");
            assert_eq!(sent.request.body.as_deref(), Some(ACCESS_BODY));
            assert_eq!(
                sent.request.headers().get("content-type").unwrap(),
                "application/json"
            );
        }
        self.reply(index, 200, body)
    }

    fn get(&self, index: usize, operation: &str, target: &str) {
        let traffic = self.runtime.traffic.0.borrow();
        let sent = &traffic.sends[index];
        assert_eq!(sent.scope.lease(), Some(CREDENTIALS.lease));
        assert_eq!(sent.request.kind.method(), "GET");
        assert_eq!(sent.request.operation, operation);
        assert_eq!(sent.request.target, target);
        assert_eq!(
            sent.request.headers().get("accept").unwrap(),
            "application/json"
        );
        assert!(sent.request.body.is_none());
    }

    fn sends(&self) -> usize {
        self.runtime.traffic.0.borrow().sends.len()
    }

    fn response(&mut self, index: usize, response: Response) -> Vec<ActionsReadTerminal> {
        let attempt = self.runtime.traffic.0.borrow().sends[index].attempt;
        let completed = self.runtime.reads.complete(attempt, Ok(response));
        self.handle(&completed)
    }

    fn reply(&mut self, index: usize, status: u16, body: &str) -> Vec<ActionsReadTerminal> {
        self.response(
            index,
            Response {
                status,
                body: body.as_bytes().to_vec(),
                cache: CacheHeaders::default(),
                rate_limit: None,
            },
        )
    }

    fn handle(&mut self, completions: &[Completion]) -> Vec<ActionsReadTerminal> {
        completions
            .iter()
            .filter_map(|completion| {
                self.driver.complete(
                    &mut self.runtime.reads,
                    ActionsScopes {
                        dashboard: DashboardScope {
                            catalog: &self.runtime.catalog,
                            generation: self.runtime.generation,
                        },
                        viewer: Some(&self.viewer),
                    },
                    completion,
                    &Fields,
                )
            })
            .collect()
    }
}

fn action_run(head: &str, attempt: i64) -> String {
    r#"{"id":99,"run_attempt":ATTEMPT,"head_sha":"HEAD","created_at":"2026-10-10T00:00:00Z","status":"completed","conclusion":"failure","html_url":"https://github.com/elsewhere/library/actions/runs/99"}"#
        .replace("HEAD", head)
        .replace("ATTEMPT", &attempt.to_string())
}

fn action_job(head: &str, attempt: Option<i64>) -> String {
    let attempt = attempt.map_or(String::new(), |attempt| {
        format!("\"run_attempt\":{attempt},")
    });
    format!(
        r#"{{"id":50,"run_id":99,{attempt}"head_sha":"{head}","status":"completed","html_url":"https://github.com/elsewhere/library/actions/runs/99/job/50"}}"#
    )
}

fn access(head: &str, permission: &str) -> String {
    format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{head}","repository":{{"viewerPermission":"{permission}"}}}}}}}}}}"#
    )
}

fn jobs(total: Option<usize>, ids: impl IntoIterator<Item = usize>) -> String {
    let entries = ids.into_iter().map(|id| format!(
        r#"{{"id":{id},"name":"Build {id}","status":"completed","steps":[{{"number":2,"name":"Build","status":"completed"}}]}}"#,
    )).collect::<Vec<_>>().join(",");
    let count = total.map_or(String::new(), |total| format!("\"total_count\":{total},"));
    format!(r#"{{{count}"jobs":[{entries}]}}"#)
}

fn only(terminal: Vec<ActionsReadTerminal>) -> ActionsReadTerminal {
    let [terminal]: [ActionsReadTerminal; 1] = terminal.try_into().unwrap();
    terminal
}

fn current(run_id: i64, expected_attempt: Option<i64>) -> ActionsRead {
    ActionsRead::CurrentAttemptJobs {
        run_id,
        expected_attempt,
    }
}

#[test]
fn dashboard_run_and_viewer_job_details_preserve_attempts_permissions_and_exact_wire() {
    let mut fixture = AttemptFixture::new();
    let run = action_run(fixture.head(), 3);
    let id = fixture
        .start(
            fixture.dashboard.clone(),
            ActionsRead::Details(ActionsTarget::Run(99)),
        )
        .unwrap();
    fixture.get(0, "actionsCheckRun", RUN);
    assert!(fixture.reply(0, 200, &run).is_empty());
    let read = access(fixture.head(), "READ");
    let terminal = only(fixture.graph_access(1, "actionsCheckAccess", &read));
    assert_eq!(terminal.id, id);
    assert!(
        terminal
            .revalidate(&fixture.runtime.reads, fixture.scopes())
            .is_ok()
    );
    let ActionsReadResult::Details {
        run: returned,
        job: None,
        viewer_can_retry: false,
    } = terminal.result.unwrap()
    else {
        panic!("expected run-only details with read permission")
    };
    assert_eq!(
        (
            returned.id,
            returned.attempt,
            returned.conclusion.as_deref()
        ),
        (99, 3, Some("failure"))
    );
    let created = returned.created_at;
    assert!(!returned.retry_limit_reached(created + Duration::from_secs(30 * 24 * 60 * 60)));
    assert!(returned.retry_limit_reached(created + Duration::from_secs(30 * 24 * 60 * 60 + 1)));

    let origin = fixture.viewer_origin();
    let id = fixture
        .start(
            origin.clone(),
            ActionsRead::Details(ActionsTarget::Job {
                id: 50,
                run_id: Some(99),
            }),
        )
        .unwrap();
    fixture.get(2, "actionsCheckJob", JOB);
    let job = action_job(&fixture.head().to_ascii_uppercase(), Some(2)).replacen(
        r#""status":"completed""#,
        r#""name":"Integration tests","status":"completed","steps":[{"name":"Run integration tests","conclusion":"failure"}]"#,
        1,
    );
    assert!(fixture.reply(2, 200, &job).is_empty());
    fixture.get(3, "actionsCheckRun", RUN);
    assert!(fixture.reply(3, 200, &run).is_empty());
    let maintain = access(fixture.head(), "MAINTAIN");
    let terminal = only(fixture.graph_access(4, "actionsCheckAccess", &maintain));
    assert_eq!(terminal.id, id);
    assert_eq!(terminal.origin, origin);
    let ActionsReadResult::Details {
        run,
        job: Some(job),
        viewer_can_retry: true,
    } = terminal.result.unwrap()
    else {
        panic!("expected job diagnostics with write permission")
    };
    assert_eq!((run.attempt, job.id, job.attempt), (3, 50, Some(2)));
    assert_eq!(job.name.as_deref(), Some("Integration tests"));
    assert_eq!(job.failed_step.as_deref(), Some("Run integration tests"));
    assert_eq!(fixture.sends(), 5);
}

#[test]
fn direct_job_without_attempt_is_retained_and_inconsistent_identity_fails_early() {
    let mut fixture = AttemptFixture::new();
    let viewer = fixture.viewer_origin();
    let target = |expected| {
        ActionsRead::Details(ActionsTarget::Job {
            id: 50,
            run_id: expected,
        })
    };
    let job = action_job(fixture.head(), None);
    fixture.start(viewer.clone(), target(Some(98))).unwrap();
    assert_eq!(
        only(fixture.reply(0, 200, &job)).result,
        Err(ActionsReadError::UnsupportedCheck)
    );
    assert_eq!(fixture.sends(), 1);

    fixture.start(viewer.clone(), target(None)).unwrap();
    let impossible = action_job(fixture.head(), Some(4));
    assert!(fixture.reply(1, 200, &impossible).is_empty());
    let run = action_run(fixture.head(), 3);
    assert_eq!(
        only(fixture.reply(2, 200, &run)).result,
        Err(ActionsReadError::UnsupportedCheck)
    );
    assert_eq!(fixture.sends(), 3);

    fixture.start(viewer, target(Some(99))).unwrap();
    assert!(fixture.reply(3, 200, &job).is_empty());
    let run = action_run(fixture.head(), 51);
    assert!(fixture.reply(4, 200, &run).is_empty());
    let admin = access(fixture.head(), "ADMIN");
    let terminal = only(fixture.graph_access(5, "actionsCheckAccess", &admin));
    let ActionsReadResult::Details {
        run,
        job: Some(job),
        viewer_can_retry: true,
    } = terminal.result.unwrap()
    else {
        panic!("expected details")
    };
    assert_eq!(job.attempt, None);
    assert!(run.retry_limit_reached(run.created_at));
    assert_eq!(fixture.sends(), 6);
}

#[test]
fn exact_attempt_jobs_page_31_100_101_items_from_both_authorities() {
    for count in [31usize, 100, 101] {
        let mut fixture = AttemptFixture::new();
        let origin = if count == 100 {
            fixture.viewer_origin()
        } else {
            fixture.dashboard.clone()
        };
        fixture.start(origin, current(99, Some(3))).unwrap();
        fixture.get(0, "actionsCheckRun", RUN);
        let run = action_run(fixture.head(), 3);
        assert!(fixture.reply(0, 200, &run).is_empty());

        let pages = count.div_ceil(30);
        for page in 1..=pages {
            let suffix = if page == 1 {
                String::new()
            } else {
                format!("?page={page}")
            };
            fixture.get(
                page,
                "listWorkflowRunJobs",
                &format!("{RUN}/attempts/3/jobs{suffix}"),
            );
            let body = jobs(Some(count), (30 * (page - 1) + 1)..=(page * 30).min(count));
            assert!(fixture.reply(page, 200, &body).is_empty());
        }
        let write = access(fixture.head(), "WRITE");
        assert!(
            fixture
                .graph_access(pages + 1, "confirmActionsRetryAccess", &write)
                .is_empty()
        );
        fixture.get(pages + 2, "confirmActionsRetryRun", RUN);
        let terminal = only(fixture.reply(pages + 2, 200, &run));
        let ActionsReadResult::CurrentAttemptJobs {
            run,
            jobs,
            viewer_can_retry: true,
        } = terminal.result.unwrap()
        else {
            panic!("expected current-attempt jobs")
        };
        assert_eq!(run.attempt, 3);
        assert_eq!(
            jobs.iter().map(|job| job.id).collect::<Vec<_>>(),
            (1..=count as i64).collect::<Vec<_>>()
        );
        assert_eq!(jobs[0].steps[0].name, "Build");
        assert_eq!(fixture.sends(), pages + 3);
        println!(
            "current-attempt fixture: {count} jobs, {pages} pages, {} requests, zero relisting",
            fixture.sends()
        );
    }
}

#[test]
fn attempt_replacement_on_unchanged_head_discards_held_pages_and_retargets_refresh() {
    let mut fixture = AttemptFixture::new();
    let head = fixture.head().to_owned();
    let three = action_run(&head, 3);
    let four = action_run(&head, 4);
    let read = access(&head, "TRIAGE");
    fixture
        .start(fixture.dashboard.clone(), current(99, Some(3)))
        .unwrap();
    assert!(fixture.reply(0, 200, &three).is_empty());
    assert!(fixture.reply(1, 200, &jobs(Some(1), [1])).is_empty());
    assert!(
        fixture
            .graph_access(2, "confirmActionsRetryAccess", &read)
            .is_empty()
    );
    assert_eq!(
        only(fixture.reply(3, 200, &four)).result,
        Err(ActionsReadError::AttemptChanged {
            expected: 3,
            actual: 4
        })
    );

    fixture
        .start(fixture.dashboard.clone(), current(99, Some(3)))
        .unwrap();
    assert_eq!(
        only(fixture.reply(4, 200, &four)).result,
        Err(ActionsReadError::AttemptChanged {
            expected: 3,
            actual: 4
        })
    );
    assert_eq!(fixture.sends(), 5);

    fixture
        .start(fixture.dashboard.clone(), current(99, None))
        .unwrap();
    assert!(fixture.reply(5, 200, &four).is_empty());
    fixture.get(6, "listWorkflowRunJobs", &format!("{RUN}/attempts/4/jobs"));
    assert!(fixture.reply(6, 200, &jobs(Some(1), [50])).is_empty());
    assert!(
        fixture
            .graph_access(7, "confirmActionsRetryAccess", &read)
            .is_empty()
    );
    let terminal = only(fixture.reply(8, 200, &four));
    let ActionsReadResult::CurrentAttemptJobs {
        run,
        jobs,
        viewer_can_retry: false,
    } = terminal.result.unwrap()
    else {
        panic!("expected refreshed attempt with triage permission")
    };
    assert_eq!((run.attempt, jobs[0].id), (4, 50));
    assert_eq!(fixture.sends(), 9);
}

#[test]
fn attempt_jobs_fail_on_missing_changed_or_oversized_totals_duplicates_and_no_progress() {
    for (first, second) in [
        (jobs(None, [1]), None),
        (jobs(Some(0), [1]), None),
        (jobs(Some(2), [1, 1]), None),
        (jobs(Some(2), [1]), Some(jobs(Some(3), [2]))),
        (jobs(Some(2), [1]), Some(jobs(Some(2), []))),
        (jobs(Some(2), [1]), Some(jobs(Some(2), [1]))),
    ] {
        let mut fixture = AttemptFixture::new();
        fixture
            .start(fixture.dashboard.clone(), current(99, None))
            .unwrap();
        let run = action_run(fixture.head(), 3);
        assert!(fixture.reply(0, 200, &run).is_empty());
        let mut terminals = fixture.reply(1, 200, &first);
        let expected_sends = if let Some(second) = second {
            assert!(terminals.is_empty());
            terminals = fixture.reply(2, 200, &second);
            3
        } else {
            2
        };
        assert_eq!(
            only(terminals).result,
            Err(ActionsReadError::IncompleteAttemptJobs)
        );
        assert_eq!(fixture.sends(), expected_sends);
    }

    let mut fixture = AttemptFixture::with_maximum_pages(1);
    fixture
        .start(fixture.dashboard.clone(), current(99, None))
        .unwrap();
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(0, 200, &run).is_empty());
    assert_eq!(
        only(fixture.reply(1, 200, &jobs(Some(2), [1]))).result,
        Err(ActionsReadError::PageLimit)
    );
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn origin_authorities_reject_wrong_or_retired_occurrences_and_held_viewer_replies() {
    let mut fixture = AttemptFixture::new();
    let origin = fixture.viewer_origin();
    let ActionsOrigin::Viewer(issued) = origin.clone() else {
        unreachable!()
    };
    let variations = [
        ViewerActionsOrigin {
            base: Some("base".into()),
            ..issued.clone()
        },
        ViewerActionsOrigin {
            id: issued.id + 1,
            ..issued.clone()
        },
        ViewerActionsOrigin {
            incarnation: issued.incarnation + 1,
            ..issued.clone()
        },
        ViewerActionsOrigin {
            address: DashboardAddress {
                number: 3,
                ..issued.address.clone()
            },
            ..issued.clone()
        },
        ViewerActionsOrigin {
            head: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            ..issued
        },
    ];
    for forged in variations {
        assert_eq!(
            fixture.start(ActionsOrigin::Viewer(forged), current(99, None)),
            Err(ActionsReadError::ExpiredReference)
        );
    }
    assert_eq!(fixture.sends(), 0);

    fixture.start(origin.clone(), current(99, None)).unwrap();
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(0, 200, &run).is_empty());
    fixture.viewer.0 = None;
    assert_eq!(
        only(fixture.reply(1, 200, &jobs(Some(1), [1]))).result,
        Err(ActionsReadError::ExpiredReference)
    );
    assert_eq!(
        fixture.start(origin, current(99, None)),
        Err(ActionsReadError::ExpiredReference)
    );
    assert_eq!(fixture.sends(), 2);

    let dashboard = fixture.dashboard.clone();
    fixture.start(dashboard.clone(), current(99, None)).unwrap();
    assert!(fixture.reply(2, 200, &run).is_empty());
    fixture.runtime.generation.configuration += 1;
    fixture.runtime.generation.epoch += 1;
    fixture
        .runtime
        .catalog
        .install(fixture.runtime.generation)
        .unwrap();
    assert_eq!(
        only(fixture.reply(3, 200, &jobs(Some(1), [1]))).result,
        Err(ActionsReadError::StaleGeneration)
    );
    assert_eq!(
        fixture.start(dashboard, current(99, None)),
        Err(ActionsReadError::StaleGeneration)
    );
    assert_eq!(fixture.sends(), 4);
}

#[test]
fn denied_expired_throttled_and_changed_head_replies_remain_typed() {
    let mut fixture = AttemptFixture::new();
    let read = ActionsRead::Details(ActionsTarget::Run(99));
    for (index, (status, error)) in [
        (403, ActionsReadError::PermissionDenied),
        (404, ActionsReadError::ResourceUnavailable(404)),
        (410, ActionsReadError::ResourceUnavailable(410)),
    ]
    .into_iter()
    .enumerate()
    {
        fixture.start(fixture.dashboard.clone(), read).unwrap();
        assert_eq!(only(fixture.reply(index, status, "{}")).result, Err(error));
    }

    fixture.start(fixture.dashboard.clone(), read).unwrap();
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(3, 200, &run).is_empty());
    let changed = access("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "WRITE");
    assert_eq!(
        only(fixture.graph_access(4, "actionsCheckAccess", &changed)).result,
        Err(ActionsReadError::Detail(DetailError::ChangedHead))
    );

    fixture.start(fixture.dashboard.clone(), read).unwrap();
    let limit = RateLimit {
        kind: LimitKind::Secondary,
        status: 403,
        resource: None,
        retry_at: Duration::from_secs(60),
    };
    assert_eq!(
        only(fixture.response(
            5,
            Response {
                status: 403,
                body: Vec::new(),
                cache: CacheHeaders::default(),
                rate_limit: Some(limit.clone()),
            }
        ))
        .result,
        Err(ActionsReadError::Detail(DetailError::Read(
            ReadError::RateLimited(limit)
        )))
    );
    assert_eq!(fixture.sends(), 6);
}

#[test]
fn shared_send_cancellation_and_terminal_reference_revalidation_are_independent() {
    let mut fixture = AttemptFixture::new();
    let read = ActionsRead::Details(ActionsTarget::Run(99));
    let dashboard = fixture.start(fixture.dashboard.clone(), read).unwrap();
    let viewer = fixture.start(fixture.viewer_origin(), read).unwrap();
    assert_eq!(fixture.sends(), 1);
    assert_eq!(
        fixture
            .driver
            .cancel(&mut fixture.runtime.reads, dashboard)
            .unwrap()
            .result,
        Err(ActionsReadError::Detail(DetailError::Read(
            ReadError::Cancelled
        )))
    );
    assert!(fixture.runtime.traffic.0.borrow().cancels.is_empty());
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(0, 200, &run).is_empty());
    let write = access(fixture.head(), "WRITE");
    let terminal = only(fixture.graph_access(1, "actionsCheckAccess", &write));
    assert_eq!(terminal.id, viewer);
    assert!(
        terminal
            .revalidate(&fixture.runtime.reads, fixture.scopes())
            .is_ok()
    );
    fixture.viewer.0 = None;
    assert_eq!(
        terminal.revalidate(&fixture.runtime.reads, fixture.scopes()),
        Err(ActionsReadError::ExpiredReference)
    );
    assert_eq!(fixture.sends(), 2);
}

#[test]
fn same_account_lease_replacement_cannot_rebind_an_issued_viewer_occurrence() {
    let mut fixture = AttemptFixture::new();
    let viewer = fixture.viewer_origin();
    let read = ActionsRead::Details(ActionsTarget::Run(99));
    fixture.start(viewer.clone(), read).unwrap();
    let retired = fixture
        .runtime
        .reads
        .install_credentials(CredentialScope {
            session: CREDENTIALS.session,
            lease: LeaseId(CREDENTIALS.lease.0 + 1),
        })
        .unwrap();
    assert_eq!(
        only(fixture.handle(&retired)).result,
        Err(ActionsReadError::ChangedSession)
    );
    let run = action_run(fixture.head(), 3);
    assert!(fixture.reply(0, 200, &run).is_empty());
    assert_eq!(
        fixture.start(viewer, read),
        Err(ActionsReadError::ExpiredReference)
    );

    let ActionsOrigin::Dashboard(mut forged) = fixture.dashboard.clone() else {
        unreachable!()
    };
    forged.id += 1;
    assert_eq!(
        fixture.start(ActionsOrigin::Dashboard(forged), read),
        Err(ActionsReadError::StaleReference)
    );
    assert_eq!(fixture.sends(), 1);
}
