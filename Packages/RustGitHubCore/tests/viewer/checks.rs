use super::*;
use gh_rust_github_core::dashboard_details::{
    DashboardScope, DetailEndpoints, DetailFields, DetailUrlParts, attempts::*,
};
use std::time::{SystemTime, UNIX_EPOCH};

const FIRST: &[u8] = include_bytes!("../fixtures/viewer/checks-first.request.json");
const NEXT: &[u8] = include_bytes!("../fixtures/viewer/checks-next.request.json");
const CHECKS: &[u8] = include_bytes!("../fixtures/viewer/checks-first.response.json");
const UPPER_HEAD: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const NEW_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn subscribe(f: &mut Fixture, after: Option<&str>) -> Subscription {
    f.viewer
        .subscribe_checks(after, GENERATION, &f.endpoints, &mut f.reads)
        .unwrap()
}

fn reply(f: &mut Fixture, status: u16, body: impl AsRef<[u8]>) -> Completion {
    let attempt = f.wire.0.borrow().sent.last().unwrap().0;
    let mut replies = f
        .reads
        .complete(attempt, Ok(response(status, body.as_ref())));
    assert_eq!(replies.len(), 1);
    replies.pop().unwrap()
}

fn complete(
    f: &mut Fixture,
    status: u16,
    body: impl AsRef<[u8]>,
) -> Result<ViewerCheckPage, ViewerReadError> {
    let completion = reply(f, status, body);
    f.viewer
        .complete_checks(completion, GENERATION, &f.reads, fixture_url)
}

fn fixture_url(raw: &str) -> Option<String> {
    raw.starts_with("https://").then(|| raw.to_owned())
}

fn empty_page(head: &str) -> String {
    envelope(&format!(
        r#"{{"headRefOid":"{head}","commits":{{"nodes":[{{"commit":{{"statusCheckRollup":null}}}}]}}}}"#
    ))
}

// Keep the recorded Swift requests byte-pinned, with the combined verdict field
// as the only addition to either Rust request.
fn with_rollup_state(swift_request: &[u8]) -> String {
    std::str::from_utf8(swift_request)
        .unwrap()
        .replace(r"statusCheckRollup {\n", r"statusCheckRollup {\n  state\n")
}

#[test]
fn checks_are_independent_and_match_swift_requests_and_typed_rows() {
    let mut f = Fixture::new();
    assert_eq!(
        f.viewer.conversation().unwrap().read(),
        &ViewerRead::Conversation
    );
    assert!(f.viewer.request_files().unwrap().is_some());
    assert!(f.wire.0.borrow().sent.is_empty());
    assert_eq!(
        f.viewer
            .subscribe_checks(Some("forged"), GENERATION, &f.endpoints, &mut f.reads),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    let first = subscribe(&mut f, None);
    assert_post(
        &f.wire.0.borrow().sent[0].1,
        "pullRequestChecks",
        with_rollup_state(FIRST).as_bytes(),
    );
    assert_eq!(
        f.viewer
            .subscribe_checks(None, GENERATION, &f.endpoints, &mut f.reads),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    let page = complete(&mut f, 200, CHECKS).unwrap();
    assert_eq!(page.head.as_deref(), Some(UPPER_HEAD));
    assert!(page.has_next_page);
    assert_eq!(page.end_cursor.as_deref(), Some("checks-next"));
    assert_eq!(page.checks.len(), 3);
    let [job, external, policy] = page.checks.as_slice() else {
        unreachable!()
    };
    assert_eq!(job.id(), "CR_fixture_1");
    assert_eq!(job.status, "IN_PROGRESS");
    assert_eq!(job.conclusion, None);
    assert_eq!(
        job.url.as_deref(),
        Some("https://github.com/fixture/project/actions/runs/99/job/50")
    );
    assert_eq!(
        job.suite
            .as_ref()
            .unwrap()
            .app
            .as_ref()
            .unwrap()
            .slug
            .as_deref(),
        Some("github-actions")
    );
    assert_eq!(external.id(), "external/scan:https://ci.example.test/42");
    assert_eq!(external.status, "COMPLETED");
    assert_eq!(external.conclusion.as_deref(), Some("FAILURE"));
    assert_eq!(external.suite, None);
    assert_eq!(policy.conclusion.as_deref(), Some("NEUTRAL"));
    assert_eq!(policy.suite, Some(ViewerCheckSuite { app: None }));
    let origin = page.actions_reference.unwrap();
    assert_eq!(origin.head, HEAD);
    assert_eq!(origin.base, None);
    assert_eq!(origin.address, *f.viewer.address());
    let scope = f.viewer.scope();
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    assert_eq!(authority.resolve(&origin).unwrap().scope, scope);

    subscribe(&mut f, Some("checks-next"));
    f.viewer.cancel_checks(first, &mut f.reads);
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        "pullRequestChecks",
        with_rollup_state(NEXT).as_bytes(),
    );
    let page = complete(&mut f, 200, empty_page(UPPER_HEAD)).unwrap();
    assert_eq!(page.actions_reference, Some(origin));
    assert!(!page.has_next_page);
    assert_eq!(page.end_cursor, None);
    assert_eq!(page.checks, []);
    assert_eq!(f.wire.0.borrow().sent.len(), 2);
    for (_, request) in &f.wire.0.borrow().sent {
        assert_eq!(request.maximum_response_bytes(), Some(LARGE_RESPONSE_BYTES));
    }
}

#[test]
fn checks_decode_empty_and_malformed_pages_without_issuing_an_unusable_head() {
    let mut f = Fixture::new();
    for body in [
        envelope(r#"{"commits":{}}"#),
        empty_page("not-a-sha"),
        envelope(r#"{"headRefOid":null,"commits":{"nodes":null}}"#),
    ] {
        subscribe(&mut f, None);
        let page = complete(&mut f, 200, body).unwrap();
        assert_eq!(page.checks, []);
        assert_eq!(page.actions_reference, None);
        assert!(!page.has_next_page);
    }
    subscribe(&mut f, None);
    let sha256 = "A".repeat(64);
    assert_eq!(
        complete(&mut f, 200, empty_page(&sha256))
            .unwrap()
            .actions_reference
            .unwrap()
            .head,
        sha256.to_lowercase()
    );
    for (body, error) in [
        (envelope("null"), ViewerReadError::MissingPullRequest),
        (
            envelope(r#"{"commits":{"nodes":[null]}}"#),
            ViewerReadError::InvalidField("commit"),
        ),
        (
            envelope(r#"{"commits":false}"#),
            ViewerReadError::InvalidField("commits"),
        ),
        (
            envelope(r#"{"commits":{"totalCount":false}}"#),
            ViewerReadError::InvalidField("totalCount"),
        ),
        (
            String::from_utf8_lossy(CHECKS).replace("https://ci.example.test/42", "unparseable"),
            ViewerReadError::InvalidField("targetUrl"),
        ),
        (
            String::from_utf8_lossy(CHECKS).replace("checks-next", ""),
            ViewerReadError::Viewer(ViewerError::InvalidCursor),
        ),
        (
            String::from_utf8_lossy(CHECKS).replace(
                "                    null,",
                &format!("{},", vec!["null"; 100].join(",")),
            ),
            ViewerReadError::InvalidField("contexts.nodes"),
        ),
        (
            r#"{"errors":[{"message":"Resource not accessible"}],"data":{"repository":null}}"#
                .into(),
            ViewerReadError::GraphQl(vec!["Resource not accessible".into()]),
        ),
    ] {
        subscribe(&mut f, None);
        assert_eq!(complete(&mut f, 200, body), Err(error));
    }
    subscribe(&mut f, None);
    assert_eq!(
        complete(&mut f, 403, b"denied"),
        Err(ViewerReadError::Read(ReadError::HttpStatus(403)))
    );
    subscribe(&mut f, None);
    complete(&mut f, 200, CHECKS).unwrap();
    subscribe(&mut f, Some("checks-next"));
    assert_eq!(
        complete(&mut f, 200, CHECKS),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
}

#[test]
fn checks_occurrence_is_bound_to_the_exact_viewer_and_retired_with_the_lease() {
    let mut f = Fixture::new();
    let (catalog, reference) = dashboard();
    let mut peer = ViewerReads::from_dashboard(&catalog, GENERATION, &reference, &f.reads).unwrap();
    let dropped = subscribe(&mut f, None);
    let shared = peer
        .subscribe_checks(None, GENERATION, &f.endpoints, &mut f.reads)
        .unwrap();
    f.viewer.cancel_checks(dropped, &mut f.reads);
    assert!(f.wire.0.borrow().cancelled.is_empty());
    let completion = reply(&mut f, 200, CHECKS);
    assert_eq!(completion.subscription, shared);
    let origin = peer
        .complete_checks(completion, GENERATION, &f.reads, fixture_url)
        .unwrap()
        .actions_reference
        .unwrap();
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    assert!(authority.resolve(&origin).is_none());
    subscribe(&mut f, None);
    let issued = complete(&mut f, 200, CHECKS)
        .unwrap()
        .actions_reference
        .unwrap();
    assert_ne!(issued.id, origin.id);
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    for forged in [
        ViewerActionsOrigin {
            id: origin.id,
            ..issued.clone()
        },
        ViewerActionsOrigin {
            incarnation: issued.incarnation + 1,
            ..issued.clone()
        },
        ViewerActionsOrigin {
            address: DashboardAddress {
                number: 2,
                ..issued.address.clone()
            },
            ..issued.clone()
        },
        ViewerActionsOrigin {
            generation: DashboardGeneration {
                epoch: GENERATION.epoch + 1,
                ..GENERATION
            },
            ..issued.clone()
        },
        ViewerActionsOrigin {
            head: NEW_HEAD.into(),
            ..issued.clone()
        },
        ViewerActionsOrigin {
            base: Some(HEAD.into()),
            ..issued.clone()
        },
    ] {
        assert!(authority.resolve(&forged).is_none());
    }
    let cancelled = subscribe(&mut f, Some("checks-next"));
    let cancelled_attempt = f.wire.0.borrow().sent.last().unwrap().0;
    f.viewer.cancel_checks(cancelled, &mut f.reads);
    assert_eq!(f.wire.0.borrow().cancelled.as_slice(), &[cancelled_attempt]);
    assert!(
        f.reads
            .complete(cancelled_attempt, Ok(response(200, CHECKS)))
            .is_empty()
    );
    subscribe(&mut f, Some("checks-next"));
    let held = reply(&mut f, 200, empty_page(UPPER_HEAD));
    peer.retire();
    assert!(matches!(
        peer.checks_authority(GENERATION, &f.reads),
        Err(ViewerError::Retired)
    ));
    f.reads
        .install_credentials(CredentialScope {
            lease: LeaseId(10),
            ..CREDENTIALS
        })
        .unwrap();
    assert_eq!(
        f.viewer
            .complete_checks(held, GENERATION, &f.reads, |_| panic!(
                "retired reply decoded"
            )),
        Err(ViewerReadError::Viewer(ViewerError::Retired))
    );
    assert!(matches!(
        f.viewer.checks_authority(GENERATION, &f.reads),
        Err(ViewerError::Retired)
    ));
    assert_eq!(
        f.viewer
            .subscribe_checks(None, GENERATION, &f.endpoints, &mut f.reads),
        Err(ViewerReadError::Viewer(ViewerError::Retired))
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 4);
}

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        fixture_url(value)
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, _: &str) -> Option<SystemTime> {
        Some(UNIX_EPOCH)
    }
}

#[test]
fn issued_checks_authorize_only_current_actions_reads_with_separate_permission() {
    let mut f = Fixture::new();
    let (catalog, dashboard_origin) = dashboard();
    let mut actions = ActionsReads::new(DetailEndpoints {
        rest_origin: f.endpoints.rest_origin.clone(),
        rest_base_path: f.endpoints.rest_base_path.clone(),
        graphql_origin: f.endpoints.graphql_origin.clone(),
        graphql_target: f.endpoints.graphql_target.clone(),
        maximum_response_bytes: 4096,
        maximum_job_pages: 4,
    });
    let dashboard = DashboardScope {
        catalog: &catalog,
        generation: GENERATION,
    };
    let run = format!(
        r#"{{"id":99,"head_sha":"{HEAD}","run_attempt":3,"created_at":"2026-10-10T00:00:00Z","status":"completed","conclusion":"failure"}}"#
    );
    let read = ActionsRead::Details(ActionsTarget::Run(99));
    subscribe(&mut f, None);
    let issued = complete(&mut f, 200, CHECKS)
        .unwrap()
        .actions_reference
        .unwrap();
    let origin = ActionsOrigin::Viewer(issued.clone());

    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    let scopes = ActionsScopes {
        dashboard,
        viewer: Some(&authority),
    };
    actions
        .start(&mut f.reads, scopes, origin.clone(), read)
        .unwrap();
    assert_eq!(
        f.wire.0.borrow().sent[1].1.target,
        "/repos/fixture/project/actions/runs/99"
    );
    let run_reply = reply(&mut f, 200, &run);
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    let scopes = ActionsScopes {
        dashboard,
        viewer: Some(&authority),
    };
    assert!(
        actions
            .complete(&mut f.reads, scopes, &run_reply, &Fields)
            .is_none()
    );
    assert_eq!(f.wire.0.borrow().sent[2].1.operation, "actionsCheckAccess");
    let locked_down = envelope(&format!(
        r#"{{"headRefOid":"{HEAD}","repository":{{"viewerPermission":"READ"}}}}"#
    ));
    let permission = reply(&mut f, 200, locked_down);
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    let scopes = ActionsScopes {
        dashboard,
        viewer: Some(&authority),
    };
    let terminal = actions
        .complete(&mut f.reads, scopes, &permission, &Fields)
        .unwrap();
    assert!(matches!(
        terminal.result,
        Ok(ActionsReadResult::Details {
            viewer_can_retry: false,
            ..
        })
    ));
    actions
        .start(&mut f.reads, scopes, origin.clone(), read)
        .unwrap();

    let old_run = reply(&mut f, 200, &run);
    subscribe(&mut f, Some("checks-next"));
    assert_eq!(
        complete(&mut f, 200, empty_page(NEW_HEAD)),
        Err(ViewerReadError::Viewer(ViewerError::ChecksHeadChanged))
    );
    let authority = f.viewer.checks_authority(GENERATION, &f.reads).unwrap();
    let scopes = ActionsScopes {
        dashboard,
        viewer: Some(&authority),
    };
    assert!(catalog.resolve(GENERATION, &dashboard_origin).is_ok());
    assert_eq!(
        terminal.revalidate(&f.reads, scopes),
        Err(ActionsReadError::ExpiredReference)
    );
    let expired = actions
        .complete(&mut f.reads, scopes, &old_run, &Fields)
        .unwrap();
    assert_eq!(expired.result, Err(ActionsReadError::ExpiredReference));
    assert_eq!(
        actions.start(&mut f.reads, scopes, origin, read),
        Err(ActionsReadError::ExpiredReference)
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 5);
    subscribe(&mut f, None);
    let replacement = complete(&mut f, 200, empty_page(NEW_HEAD))
        .unwrap()
        .actions_reference
        .unwrap();
    assert_ne!(replacement.id, issued.id);
    assert_eq!(replacement.head, NEW_HEAD);
    assert_eq!(f.wire.0.borrow().sent.len(), 6);
}
