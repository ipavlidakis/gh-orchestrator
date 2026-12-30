use super::*;

const BLANK_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/reviewers-blank.request.json");
const SEARCH_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/reviewers-first.request.json");
const REVIEWERS_NEXT: &[u8] = include_bytes!("../fixtures/viewer/reviewers-next.request.json");
const LIFECYCLE_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/lifecycle.request.json");
const PEOPLE: &[u8] = include_bytes!("../fixtures/viewer/reviewers.response.json");
const STATUS: &[u8] = include_bytes!("../fixtures/viewer/lifecycle.response.json");
const QUERY: &str = "  Octo/π+\"dev\"  ";
const CURSOR: &str = "reviewer/π+\"cursor\"";
const OPERATION: &str = "pullRequestLifecycleStatus";

fn search<'a>(query: &'a str, after: Option<&'a str>) -> ViewerConversationRead<'a> {
    ViewerConversationRead::Search {
        kind: ViewerSearch::Reviewers,
        query,
        after,
    }
}

fn people(result: ViewerConversationResult) -> ViewerConnection<ViewerReviewer> {
    let ViewerConversationResult::Reviewers(people) = result else {
        panic!("expected reviewers")
    };
    people
}

fn status(result: ViewerConversationResult) -> ViewerLifecycleStatus {
    let ViewerConversationResult::LifecycleStatus(status) = result else {
        panic!("expected lifecycle status")
    };
    status
}

fn refresh(f: &mut Fixture) -> ViewerLifecycleRefresh {
    f.viewer
        .subscribe_lifecycle_status(scope(&f.catalog), &f.endpoints, &mut f.reads)
}

#[test]
fn reviewer_lookup_preserves_blank_search_opaque_cursors_and_server_order() {
    let mut f = Fixture::new();
    assert!(f.viewer.conversation().is_ok());
    assert!(f.viewer.request_patch(1).unwrap().is_none());
    assert!(f.wire.0.borrow().sent.is_empty());
    subscribe(&mut f, search("", None));
    assert_post(
        &f.wire.0.borrow().sent[0].1,
        "findPullRequestReviewers",
        BLANK_REQUEST,
    );
    let first = people(last(&mut f, PEOPLE).unwrap());
    assert_eq!(
        first
            .nodes
            .iter()
            .map(|person| person.id.as_str())
            .collect::<Vec<_>>(),
        ["U2", "U1", "U3"]
    );
    assert_eq!(first.nodes[0].name.as_deref(), Some("Zeta"));
    assert_eq!(
        first.nodes[0].actor.avatar_url.as_deref(),
        Some("https://example.test/avatar")
    );
    assert_eq!(
        first.nodes[0].actor.url.as_deref(),
        Some("https://github.com/zeta")
    );
    assert_eq!(first.nodes[1].name, None);
    assert_eq!(first.nodes[1].actor.avatar_url, None);
    assert_eq!(first.nodes[2].actor.login, "octo");
    assert_eq!(first.page_info.next_cursor(None).unwrap(), Some(CURSOR));
    assert_eq!(f.wire.0.borrow().sent.len(), 1);
    subscribe(&mut f, search(QUERY, None));
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        "findPullRequestReviewers",
        SEARCH_REQUEST,
    );
    let second_search = people(last(&mut f, PEOPLE).unwrap());
    let after = second_search.page_info.next_cursor(None).unwrap();
    assert_eq!(
        f.viewer.subscribe_conversation(
            search("", after),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    subscribe(&mut f, search(QUERY, after));
    assert_post(
        &f.wire.0.borrow().sent[2].1,
        "findPullRequestReviewers",
        REVIEWERS_NEXT,
    );
    assert_eq!(
        last(&mut f, PEOPLE),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    subscribe(&mut f, search(QUERY, after));
    let terminal = r#"{"data":{"repository":{"assignableUsers":{"nodes":[],"pageInfo":{"hasNextPage":false,"endCursor":"terminal"}}}}}"#;
    let page = people(last(&mut f, terminal).unwrap());
    assert_eq!(page.nodes, []);
    assert_eq!(page.page_info.end_cursor.as_deref(), Some("terminal"));
    assert_eq!(page.page_info.next_cursor(after).unwrap(), None);
    assert_eq!(f.wire.0.borrow().sent.len(), 4);
}

#[test]
fn reviewer_replacement_cancels_only_its_viewer_and_fences_old_pages_and_leases() {
    let mut f = Fixture::new();
    let reference = publish_head(&mut f.catalog, HEAD);
    let mut peer =
        ViewerReads::from_dashboard(&f.catalog, GENERATION, &reference, &f.reads).unwrap();
    subscribe(&mut f, search("", None));
    let peer_subscriber = peer
        .subscribe_conversation(
            search("", None),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads,
        )
        .unwrap();
    assert_eq!(f.wire.0.borrow().sent.len(), 1);

    subscribe(&mut f, search(QUERY, None));
    assert!(f.wire.0.borrow().cancelled.is_empty());
    let mut shared = reply(&mut f, 0, 200, PEOPLE);
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].subscription, peer_subscriber);
    peer.complete_conversation(
        shared.pop().unwrap(),
        scope(&f.catalog),
        &mut f.reads,
        &Fields,
    )
    .unwrap();

    let old = reply(&mut f, 1, 200, b"old query must not decode")
        .pop()
        .unwrap();
    let cancelled = subscribe(&mut f, search("", None));
    assert_eq!(
        apply(&mut f, old),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    f.viewer.cancel_conversation(cancelled, &mut f.reads);
    assert_eq!(
        f.wire.0.borrow().cancelled.as_slice(),
        &[f.wire.0.borrow().sent[2].0]
    );
    assert!(reply(&mut f, 2, 200, PEOPLE).is_empty());

    subscribe(&mut f, search("", None));
    let held = reply(&mut f, 3, 200, b"old lease must not decode")
        .pop()
        .unwrap();
    f.reads
        .install_credentials(CredentialScope {
            lease: LeaseId(10),
            ..CREDENTIALS
        })
        .unwrap();
    assert_eq!(
        apply(&mut f, held),
        Err(ViewerReadError::Viewer(ViewerError::Retired))
    );
    assert_eq!(
        peer.synchronize_conversation(scope(&f.catalog), &mut f.reads),
        Err(ViewerError::Retired)
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 4);
}

#[test]
fn lifecycle_refresh_invalidates_only_matching_authenticated_read_variables() {
    let mut f = Fixture::new();
    let first = refresh(&mut f);
    assert!(first.invalidated.is_empty());
    let initial = first.subscription.unwrap();
    let raw = f.wire.0.borrow().sent[0].1.clone();
    assert_post(&raw, OPERATION, LIFECYCLE_REQUEST);
    let auth = f.viewer.scope();
    let coalesced = f.reads.subscribe(auth, raw.clone()).unwrap();
    assert_eq!(f.wire.0.borrow().sent.len(), 1);
    let casing = String::from_utf8_lossy(LIFECYCLE_REQUEST).replace(
        r#""name":"project","number":1,"owner":"fixture""#,
        r#""name":"PROJECT","number":1,"owner":"FIXTURE""#,
    );
    let mut same_pr_request = raw.clone();
    same_pr_request.body = Some(casing.into_bytes());
    let same_pr = f.reads.subscribe(auth, same_pr_request).unwrap();
    let other_body =
        String::from_utf8_lossy(LIFECYCLE_REQUEST).replace(r#""number":1"#, r#""number":2"#);
    let mut other_pr_request = raw.clone();
    other_pr_request.body = Some(other_body.into_bytes());
    let other_pr = f.reads.subscribe(auth, other_pr_request).unwrap();
    let mut other_repo_request = raw.clone();
    other_repo_request.body = Some(
        String::from_utf8_lossy(LIFECYCLE_REQUEST)
            .replace(r#""name":"project""#, r#""name":"another""#)
            .into_bytes(),
    );
    let other_repo = f.reads.subscribe(auth, other_repo_request).unwrap();
    subscribe(&mut f, ViewerConversationRead::Summary);
    let anonymous = f.reads.scope(Partition::Anonymous).unwrap();
    let public = f.reads.subscribe(anonymous, raw).unwrap();

    let fresh = refresh(&mut f);
    let subscriber = fresh.subscription.unwrap();
    assert_ne!(subscriber, initial);
    assert_eq!(fresh.invalidated.len(), 3);
    for expected in [initial, coalesced, same_pr] {
        assert!(
            fresh
                .invalidated
                .iter()
                .any(|completion| completion.subscription == expected
                    && completion.scope == auth
                    && completion.result == Err(ReadError::Cancelled))
        );
    }
    {
        let wire = f.wire.0.borrow();
        assert_eq!(wire.sent.len(), 7);
        assert_eq!(wire.cancelled.len(), 2);
        assert!(wire.cancelled.contains(&wire.sent[0].0));
        assert!(wire.cancelled.contains(&wire.sent[1].0));
        assert_post(&wire.sent[6].1, OPERATION, LIFECYCLE_REQUEST);
    }
    assert!(reply(&mut f, 0, 200, STATUS).is_empty());
    assert!(reply(&mut f, 1, 200, STATUS).is_empty());
    assert_eq!(reply(&mut f, 2, 200, STATUS)[0].subscription, other_pr);
    assert_eq!(reply(&mut f, 3, 200, STATUS)[0].subscription, other_repo);
    assert!(matches!(
        finish(&mut f, 4, 200, SUMMARY_RESPONSE),
        Ok(ViewerConversationResult::Summary(_))
    ));
    assert_eq!(reply(&mut f, 5, 200, STATUS)[0].subscription, public);
    let value = status(last(&mut f, STATUS).unwrap());
    assert_eq!(value.state, ViewerLifecycleState::Open);
    assert_eq!(value.id, "PR_fixture");
    assert!(value.is_draft);
    assert_eq!(value.is_archived, Some(false));
    assert_eq!(value.viewer_did_author, Some(false));
    assert_eq!(value.viewer_can_close, Some(true));
    assert_eq!(value.viewer_can_reopen, Some(false));
    assert_eq!(value.auto_merge_method, Some(ViewerMergeMethod::Rebase));
    let repository = value.repository.unwrap();
    assert!(repository.can_write());
    assert!(repository.rebase_merge_allowed);
    assert!(!repository.squash_merge_allowed);
    assert_eq!(f.wire.0.borrow().sent.len(), 7);
}

#[test]
fn lifecycle_replacement_fences_buffered_results_and_decodes_only_known_states() {
    let mut f = Fixture::new();
    refresh(&mut f).subscription.unwrap();
    let held = reply(&mut f, 0, 200, b"superseded lifecycle must not decode")
        .pop()
        .unwrap();
    let fresh = refresh(&mut f);
    assert!(fresh.invalidated.is_empty());
    fresh.subscription.unwrap();
    assert_eq!(
        apply(&mut f, held),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    let minimal =
        envelope(r#"{"id":"PR_fixture","state":"CLOSED","isDraft":false,"viewerCanReopen":true}"#);
    let closed = status(last(&mut f, minimal).unwrap());
    assert_eq!(closed.state, ViewerLifecycleState::Closed);
    assert_eq!(closed.viewer_can_reopen, Some(true));
    assert_eq!(closed.is_archived, None);
    assert_eq!(closed.repository, None);

    refresh(&mut f).subscription.unwrap();
    let minimal = envelope(r#"{"id":"PR_fixture","state":"MERGED","isDraft":false}"#);
    assert_eq!(
        status(last(&mut f, minimal).unwrap()).state,
        ViewerLifecycleState::Merged
    );
    for (body, error) in [
        (
            envelope(r#"{"id":"PR_fixture","state":"UNKNOWN","isDraft":false}"#),
            ViewerReadError::InvalidField("state"),
        ),
        (envelope("null"), ViewerReadError::MissingPullRequest),
        (
            String::from_utf8_lossy(STATUS)
                .replace(r#""viewerCanClose": true"#, r#""viewerCanClose": "true""#),
            ViewerReadError::InvalidField("viewerCanClose"),
        ),
    ] {
        refresh(&mut f).subscription.unwrap();
        assert_eq!(last(&mut f, body), Err(error));
    }

    refresh(&mut f).subscription.unwrap();
    let stale = reply(&mut f, 6, 200, b"stale checkpoint must not decode")
        .pop()
        .unwrap();
    publish_head(&mut f.catalog, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    assert_eq!(
        apply(&mut f, stale),
        Err(ViewerReadError::Viewer(ViewerError::Dashboard(
            CatalogError::StaleReference
        )))
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 7);
}

#[test]
fn lifecycle_reports_invalidated_subscribers_even_when_fresh_admission_is_throttled() {
    let mut f = Fixture::new();
    let prior = refresh(&mut f).subscription.unwrap();
    subscribe(&mut f, ViewerConversationRead::Summary);
    let attempt = f.wire.0.borrow().sent[1].0;
    let limit = RateLimit {
        kind: LimitKind::Primary,
        status: 200,
        resource: Some("graphql".into()),
        retry_at: Duration::from_secs(3_600),
    };
    let mut blocked = response(200, b"");
    blocked.rate_limit = Some(limit.clone());
    let throttled = f.reads.complete(attempt, Ok(blocked)).pop().unwrap();
    assert_eq!(
        apply(&mut f, throttled),
        Err(ViewerReadError::Read(ReadError::RateLimited(limit.clone())))
    );

    let next = refresh(&mut f);
    assert_eq!(
        next.subscription,
        Err(ViewerReadError::Read(ReadError::RateLimited(limit)))
    );
    assert_eq!(next.invalidated.len(), 1);
    assert_eq!(next.invalidated[0].subscription, prior);
    assert_eq!(next.invalidated[0].result, Err(ReadError::Cancelled));
    assert_eq!(f.wire.0.borrow().sent.len(), 2);
}
