use super::*;

const FILE_CURSOR: &str = "a/b\"é\\\t";
const FILE_CURSOR_JSON: &str = r#""a\/b\"é\\\t""#;
const ISSUE_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/comment-issue.request.json");
const REVIEW_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/comment-review.request.json");
const COMMENT_RESPONSE: &[u8] = include_bytes!("../fixtures/viewer/editable-comment.response.json");
const COMMENT_OPERATION: &str = "pullRequestCommentEditPreflight";

fn revision() -> DiffRevision {
    DiffRevision {
        id: "fixture-pr".into(),
        base: "fixture-base".into(),
        head: "fixture-head".into(),
    }
}

fn file_viewed(
    f: &mut Fixture,
    path: &str,
    after: Option<&str>,
    revision: &DiffRevision,
) -> ViewerFreshRead {
    f.viewer.subscribe_file_viewed(
        path,
        after,
        revision,
        scope(&f.catalog),
        &f.endpoints,
        &mut f.reads,
    )
}

fn issue() -> ViewerCommentTarget {
    ViewerCommentTarget {
        id: "IC_fixture_1".into(),
        pull_request_id: "PR_fixture".into(),
        kind: ViewerCommentKind::Issue,
    }
}

fn review() -> ViewerCommentTarget {
    ViewerCommentTarget {
        id: "PRRC_fixture_2".into(),
        kind: ViewerCommentKind::Review,
        ..issue()
    }
}

fn comment(f: &mut Fixture, target: &ViewerCommentTarget) -> ViewerFreshRead {
    f.viewer
        .subscribe_comment(target, scope(&f.catalog), &f.endpoints, &mut f.reads)
}

fn load_summary(f: &mut Fixture) {
    subscribe(f, ViewerConversationRead::Summary);
    assert!(matches!(
        last(f, SUMMARY_RESPONSE),
        Ok(ViewerConversationResult::Summary(_))
    ));
}

fn typed_comment(result: ViewerConversationResult) -> ViewerComment {
    let ViewerConversationResult::Comment(comment) = result else {
        panic!("expected comment")
    };
    comment
}

#[test]
fn file_viewed_is_an_independent_bounded_catalog_page_with_exact_revision_and_path() {
    let mut f = Fixture::new();
    f.viewer.set_files_visible(false);
    let expected = revision();
    for state in ["VIEWED", "UNVIEWED", "DISMISSED"] {
        let start = file_viewed(&mut f, "File2100.swift", Some(FILE_CURSOR), &expected);
        assert!(start.invalidated.is_empty());
        start.subscription.unwrap();
        assert_post(
            &f.wire.0.borrow().sent.last().unwrap().1,
            "pullRequestDiffCatalog",
            OPAQUE_CURSOR,
        );
        let fresh = catalog(2_100, 2_100..=2_100, None).replace("UNVIEWED", state);
        assert_eq!(
            last(&mut f, fresh).unwrap(),
            ViewerConversationResult::FileViewed(state == "VIEWED")
        );
        assert!(f.viewer.catalog().is_none());
        assert!(f.viewer.diff_revision().is_none());
    }
    for (path, old_field, new_field, error) in [
        (
            "File2100.swift",
            "fixture-pr",
            "changed-node",
            ViewerError::DiffRevisionChanged,
        ),
        (
            "File2100.swift",
            "fixture-base",
            "changed-base",
            ViewerError::DiffRevisionChanged,
        ),
        (
            "File2100.swift",
            "fixture-head",
            "changed-head",
            ViewerError::DiffRevisionChanged,
        ),
        (
            "file2100.swift",
            "UNVIEWED",
            "VIEWED",
            ViewerError::DiffRevisionChanged,
        ),
    ] {
        file_viewed(&mut f, path, Some(FILE_CURSOR), &expected)
            .subscription
            .unwrap();
        let data = catalog(2_100, 2_100..=2_100, None).replace(old_field, new_field);
        assert_eq!(last(&mut f, data), Err(ViewerReadError::Viewer(error)));
    }
    file_viewed(&mut f, "File2100.swift", Some(FILE_CURSOR), &expected)
        .subscription
        .unwrap();
    assert_eq!(
        last(
            &mut f,
            catalog(2_100, 2_100..=2_100, Some(FILE_CURSOR_JSON))
        ),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 8);
    assert!(f.viewer.request_patch(1).unwrap().is_none());
}

#[test]
fn file_viewed_invalidates_one_address_and_cursor_without_extending_or_replacing_files() {
    let mut f = Fixture::new();
    let (page_one, attempt, first_request) = f.files();
    f.complete(
        &page_one,
        attempt,
        catalog(2, 1..=1, Some(FILE_CURSOR_JSON)),
    )
    .unwrap();
    let (page_two, attempt, scoped_request) = f.files();
    f.complete(&page_two, attempt, catalog(2, 2..=2, None))
        .unwrap();
    let scope = f.viewer.scope();
    let same_page = f.reads.subscribe(scope, scoped_request.clone()).unwrap();
    let first_page = f.reads.subscribe(scope, first_request).unwrap();
    let mut other_request = scoped_request.clone();
    other_request.body = Some(
        String::from_utf8_lossy(OPAQUE_CURSOR)
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other_pr = f.reads.subscribe(scope, other_request).unwrap();
    let anonymous = f.reads.scope(Partition::Anonymous).unwrap();
    let public = f.reads.subscribe(anonymous, scoped_request).unwrap();

    let read = file_viewed(&mut f, "File2.swift", Some(FILE_CURSOR), &revision());
    read.subscription.unwrap();
    assert_eq!(read.invalidated.len(), 1);
    assert_eq!(read.invalidated[0].subscription, same_page);
    assert_eq!(read.invalidated[0].result, Err(ReadError::Cancelled));
    assert_post(
        &f.wire.0.borrow().sent[6].1,
        "pullRequestDiffCatalog",
        OPAQUE_CURSOR,
    );
    assert!(reply(&mut f, 2, 200, b"").is_empty());
    assert_eq!(reply(&mut f, 3, 200, b"")[0].subscription, first_page);
    assert_eq!(reply(&mut f, 4, 200, b"")[0].subscription, other_pr);
    assert_eq!(reply(&mut f, 5, 200, b"")[0].subscription, public);
    let fresh = catalog(3, 2..=3, None).replace("UNVIEWED", "VIEWED");
    assert_eq!(
        last(&mut f, fresh).unwrap(),
        ViewerConversationResult::FileViewed(true)
    );
    let retained = f.viewer.catalog().unwrap();
    assert_eq!(retained.changed_files, 2);
    assert_eq!(retained.files().len(), 2);
    assert_eq!(
        retained.file("File2.swift").unwrap().0.viewer_viewed_state,
        "UNVIEWED"
    );
    assert_eq!(
        retained.file("File2.swift").unwrap().1.as_deref(),
        Some(FILE_CURSOR)
    );
    assert!(retained.file("File3.swift").is_none());
    assert!(f.viewer.request_files().unwrap().is_none());
    assert_eq!(f.wire.0.borrow().sent.len(), 7);
}

#[test]
fn comment_fetch_pins_issue_and_review_fragments_and_typed_edit_version() {
    let mut f = Fixture::new();
    assert_eq!(
        comment(&mut f, &issue()).subscription,
        Err(ViewerReadError::Viewer(ViewerError::UnavailableComment))
    );
    assert!(f.wire.0.borrow().sent.is_empty());
    load_summary(&mut f);
    comment(&mut f, &issue()).subscription.unwrap();
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        COMMENT_OPERATION,
        ISSUE_REQUEST,
    );
    let issue_comment = typed_comment(last(&mut f, COMMENT_RESPONSE).unwrap());
    assert_eq!(issue_comment.body, "Cafe\u{301}\nLatest text");
    assert_eq!(
        issue_comment.body_html.as_deref(),
        Some("<p>Latest text</p>")
    );
    assert_eq!(issue_comment.author.as_ref().unwrap().login, "editor");
    assert_eq!(issue_comment.pull_request_id.as_deref(), Some("PR_fixture"));
    assert_eq!(issue_comment.review_id, None);
    assert_eq!(issue_comment.viewer_can_update, Some(false));
    assert!(!issue_comment.can_delete());
    assert_eq!(
        issue_comment.edit_version().last_edited_at,
        Fields.date("2026-10-10T00:00:04.500Z")
    );
    assert_ne!(
        issue_comment.edit_version(),
        ViewerCommentVersion {
            body: "Café\nLatest text",
            last_edited_at: issue_comment.last_edited_at,
        }
    );
    assert_eq!(
        issue_comment.reaction_groups,
        Some(vec![ViewerReaction {
            content: ViewerReactionContent::Rocket,
            viewer_has_reacted: false,
            total_count: 2,
        }])
    );

    comment(&mut f, &review()).subscription.unwrap();
    assert_post(
        &f.wire.0.borrow().sent[2].1,
        COMMENT_OPERATION,
        REVIEW_REQUEST,
    );
    let inline = String::from_utf8_lossy(COMMENT_RESPONSE)
        .replace("IC_fixture_1", "PRRC_fixture_2")
        .replace(
            r#""pullRequest": {"id": "PR_fixture"}"#,
            r#""pullRequest": {"id":"PR_fixture"}, "pullRequestReview": {"id":"PRR_fixture"}"#,
        );
    let value = typed_comment(last(&mut f, inline).unwrap());
    assert_eq!(value.review_id.as_deref(), Some("PRR_fixture"));
    assert_eq!(f.wire.0.borrow().sent.len(), 3);
}

#[test]
fn comment_freshness_targets_one_node_and_fences_old_subscriber_and_lease() {
    let mut f = Fixture::new();
    load_summary(&mut f);
    let original = comment(&mut f, &issue()).subscription.unwrap();
    let same_node = f.wire.0.borrow().sent[1].1.clone();
    let auth = f.viewer.scope();
    let coalesced = f.reads.subscribe(auth, same_node).unwrap();
    let other = comment(&mut f, &review()).subscription.unwrap();
    let fresh = comment(&mut f, &issue());
    fresh.subscription.unwrap();
    assert_eq!(fresh.invalidated.len(), 2);
    for expected in [original, coalesced] {
        assert!(
            fresh
                .invalidated
                .iter()
                .any(|completion| completion.subscription == expected
                    && completion.scope == auth
                    && completion.result == Err(ReadError::Cancelled))
        );
    }
    assert!(reply(&mut f, 1, 200, COMMENT_RESPONSE).is_empty());
    let inline =
        String::from_utf8_lossy(COMMENT_RESPONSE).replace("IC_fixture_1", "PRRC_fixture_2");
    let other_reply = reply(&mut f, 2, 200, inline).pop().unwrap();
    assert_eq!(other_reply.subscription, other);
    assert_eq!(
        typed_comment(apply(&mut f, other_reply).unwrap()).id,
        "PRRC_fixture_2"
    );

    let buffered = reply(&mut f, 3, 200, b"superseded node must not decode")
        .pop()
        .unwrap();
    let replacement = comment(&mut f, &issue());
    assert!(replacement.invalidated.is_empty());
    replacement.subscription.unwrap();
    assert_eq!(
        apply(&mut f, buffered),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    let held = reply(&mut f, 4, 200, b"old lease must not decode")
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
    assert_eq!(f.wire.0.borrow().sent.len(), 5);
}

#[test]
fn wrong_comment_type_id_or_parent_cannot_publish() {
    let mut f = Fixture::new();
    load_summary(&mut f);
    let wrong = ViewerCommentTarget {
        pull_request_id: "another-PR".into(),
        ..issue()
    };
    assert_eq!(
        comment(&mut f, &wrong).subscription,
        Err(ViewerReadError::Viewer(ViewerError::UnavailableComment))
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 1);

    for body in [
        r#"{"data":{"node":null}}"#.into(),
        r#"{"data":{"node":{}}}"#.into(),
        String::from_utf8_lossy(COMMENT_RESPONSE).replace(
            r#""id": "IC_fixture_1""#,
            r#""__typename":"PullRequestReviewComment","id":"IC_fixture_1""#,
        ),
        String::from_utf8_lossy(COMMENT_RESPONSE).replace("IC_fixture_1", "unrelated-comment"),
        String::from_utf8_lossy(COMMENT_RESPONSE).replace("PR_fixture", "another-PR"),
        String::from_utf8_lossy(COMMENT_RESPONSE).replace(
            r#""pullRequest": {"id": "PR_fixture"}"#,
            r#""pullRequest":null"#,
        ),
    ] {
        comment(&mut f, &issue()).subscription.unwrap();
        assert_eq!(
            last(&mut f, body),
            Err(ViewerReadError::Viewer(ViewerError::UnavailableComment))
        );
    }
    assert_eq!(f.wire.0.borrow().sent.len(), 7);

    let mut files_viewer = Fixture::new();
    files_viewer.load_total(1);
    let from_files = ViewerCommentTarget {
        pull_request_id: "fixture-pr".into(),
        ..issue()
    };
    comment(&mut files_viewer, &from_files)
        .subscription
        .unwrap();
    let local_parent =
        String::from_utf8_lossy(COMMENT_RESPONSE).replace("PR_fixture", "fixture-pr");
    assert_eq!(
        typed_comment(last(&mut files_viewer, local_parent).unwrap())
            .pull_request_id
            .as_deref(),
        Some("fixture-pr")
    );
    assert_eq!(files_viewer.wire.0.borrow().sent.len(), 2);
}
