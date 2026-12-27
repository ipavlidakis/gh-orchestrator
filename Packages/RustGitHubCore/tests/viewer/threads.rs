use super::*;

const FIRST_THREADS: ViewerConversationRead<'static> =
    ViewerConversationRead::Threads { after: None };
const THREADS_FIRST: &[u8] = include_bytes!("../fixtures/viewer/threads-first.request.json");
const THREADS_NEXT: &[u8] = include_bytes!("../fixtures/viewer/threads-next.request.json");
const REPLIES_FIRST: &[u8] = include_bytes!("../fixtures/viewer/replies-first.request.json");
const REPLIES_NEXT: &[u8] = include_bytes!("../fixtures/viewer/replies-next.request.json");
const THREADS: &[u8] = include_bytes!("../fixtures/viewer/threads-first.response.json");
const REPLIES: &[u8] = include_bytes!("../fixtures/viewer/replies.response.json");
const REPLY_CURSOR: &str = "reply/π+\"cursor\"";

fn thread_page(result: ViewerConversationResult) -> ViewerConnection<ViewerReviewThread> {
    let ViewerConversationResult::Threads(page) = result else {
        panic!("expected threads")
    };
    page
}

fn reply_page(
    result: ViewerConversationResult,
    expected: &ViewerThreadReference,
) -> ViewerConnection<ViewerReviewComment> {
    let ViewerConversationResult::Replies { thread, comments } = result else {
        panic!("expected replies")
    };
    assert_eq!(&thread, expected);
    comments
}

fn seed(f: &mut Fixture) -> [ViewerThreadReference; 2] {
    subscribe(f, FIRST_THREADS);
    let list = thread_page(last(f, THREADS).unwrap());
    [
        list.nodes[0].reference.clone(),
        list.nodes[1].reference.clone(),
    ]
}

fn select<'a>(
    thread: &'a ViewerThreadReference,
    after: Option<&'a str>,
) -> ViewerConversationRead<'a> {
    ViewerConversationRead::Replies { thread, after }
}

fn only_first_thread() -> String {
    envelope(
        r#"{"reviewThreads":{"nodes":[{
        "id":"PRRT_fixture_1","path":"Sources/renamed.swift",
        "isResolved":true,"isOutdated":false,"comments":{"nodes":[],"pageInfo":{"hasNextPage":false}}
    }],"pageInfo":{"hasNextPage":false}}}"#,
    )
}

#[test]
fn explicit_thread_and_reply_pages_match_swift_requests_and_typed_rows() {
    let mut f = Fixture::new();
    assert!(f.viewer.conversation().is_ok());
    assert!(f.viewer.request_patch(1).unwrap().is_none());
    assert!(f.wire.0.borrow().sent.is_empty());
    subscribe(&mut f, FIRST_THREADS);
    let page = thread_page(last(&mut f, THREADS).unwrap());
    assert_post(
        &f.wire.0.borrow().sent[0].1,
        "pullRequestReviewThreads",
        THREADS_FIRST,
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 1);
    let [first, second] = page.nodes.as_slice() else {
        panic!("expected two threads")
    };
    assert_eq!(first.reference.id(), "PRRT_fixture_1");
    assert_eq!(first.path, "Sources/renamed.swift");
    assert_eq!(first.line, Some(15));
    assert_eq!(first.original_line, Some(9));
    assert_eq!(first.diff_side.as_deref(), Some("RIGHT"));
    assert_eq!(first.start_line, Some(12));
    assert_eq!(first.start_diff_side.as_deref(), Some("RIGHT"));
    assert_eq!(first.viewer_can_reply, Some(true));
    assert_eq!(first.viewer_can_resolve, Some(true));
    assert_eq!(first.viewer_can_unresolve, Some(false));
    assert!(second.is_outdated && second.is_resolved);
    assert_eq!(second.line, None);
    assert_eq!(second.diff_side.as_deref(), Some("LEFT"));
    assert_eq!(second.viewer_can_resolve, None);
    assert_eq!(first.comments.nodes.len(), 1);
    let inline = &first.comments.nodes[0];
    assert_eq!(inline.id, "C1");
    assert_eq!(inline.body_html.as_deref(), Some("<p>Inline</p>"));
    assert!(inline.url.ends_with("#discussion_r1"));
    assert_eq!(
        inline.created_at,
        Fields.date("2026-10-10T00:00:01Z").unwrap()
    );
    assert_eq!(inline.last_edited_at, Fields.date("2026-10-10T00:00:02Z"));
    assert_eq!(inline.author.as_ref().unwrap().login, "reviewer");
    assert_eq!(inline.review_id.as_deref(), Some("PRR_fixture"));
    assert_eq!(inline.pull_request_id, None);
    assert!(inline.can_delete());
    assert_eq!(inline.viewer_can_update, Some(true));
    assert_eq!(
        inline.reaction_groups,
        Some(vec![ViewerReaction {
            content: ViewerReactionContent::Eyes,
            viewer_has_reacted: true,
            total_count: 2,
        }])
    );
    let next_thread = page.page_info.next_cursor(None).unwrap();
    let next_reply = first.comments.page_info.next_cursor(None).unwrap();
    assert_eq!(next_thread, Some("thread-next"));
    assert_eq!(next_reply, Some(REPLY_CURSOR));

    subscribe(
        &mut f,
        ViewerConversationRead::Threads { after: next_thread },
    );
    let next = thread_page(last(&mut f, only_first_thread()).unwrap());
    assert_eq!(next.nodes[0].reference, first.reference);
    assert_eq!(next.page_info.next_cursor(next_thread).unwrap(), None);
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        "pullRequestReviewThreads",
        THREADS_NEXT,
    );
    subscribe(&mut f, select(&first.reference, next_reply));
    let comments = reply_page(last(&mut f, REPLIES).unwrap(), &first.reference);
    assert_eq!(
        comments
            .nodes
            .iter()
            .map(|comment| comment.id.as_str())
            .collect::<Vec<_>>(),
        ["C3", "C2"]
    );
    assert!(!comments.nodes[0].can_delete());
    assert_eq!(comments.nodes[0].reaction_groups, Some(vec![]));
    assert_eq!(comments.nodes[1].reaction_groups, None);
    assert_eq!(comments.nodes[1].review_id.as_deref(), Some("PRR_second"));
    assert_eq!(comments.page_info.end_cursor.as_deref(), Some("terminal"));
    assert_eq!(comments.page_info.next_cursor(next_reply).unwrap(), None);
    assert_post(
        &f.wire.0.borrow().sent[2].1,
        "reviewThreadReplies",
        REPLIES_NEXT,
    );

    subscribe(&mut f, select(&first.reference, None));
    assert_post(
        &f.wire.0.borrow().sent[3].1,
        "reviewThreadReplies",
        REPLIES_FIRST,
    );
    assert!(
        reply_page(last(&mut f, REPLIES).unwrap(), &first.reference).nodes[0]
            .author
            .is_none()
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 4);
    for (_, request) in &f.wire.0.borrow().sent {
        assert_eq!(request.maximum_response_bytes(), Some(LARGE_RESPONSE_BYTES));
    }
}

#[test]
fn replies_are_bound_to_the_issuing_viewer_and_exact_thread_through_coalescing() {
    let mut f = Fixture::new();
    let origin = publish_head(&mut f.catalog, HEAD);
    let mut peer = ViewerReads::from_dashboard(&f.catalog, GENERATION, &origin, &f.reads).unwrap();
    let [first, second] = seed(&mut f);

    assert_eq!(
        peer.subscribe_conversation(
            select(&first, None),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::UnknownThread))
    );
    peer.subscribe_conversation(FIRST_THREADS, scope(&f.catalog), &f.endpoints, &mut f.reads)
        .unwrap();
    let completion = reply(&mut f, 1, 200, THREADS).pop().unwrap();
    let peer_list = thread_page(
        peer.complete_conversation(completion, scope(&f.catalog), &mut f.reads, &Fields)
            .unwrap(),
    );
    let peer_ref = &peer_list.nodes[0].reference;
    assert_eq!(peer_ref.id(), first.id());
    assert_ne!(peer_ref, &first);
    assert_eq!(
        f.viewer.subscribe_conversation(
            select(peer_ref, None),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::UnknownThread))
    );

    let original = subscribe(&mut f, select(&first, None));
    let coalesced = peer
        .subscribe_conversation(
            select(peer_ref, None),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads,
        )
        .unwrap();
    let second_subscriber = subscribe(&mut f, select(&second, None));
    assert_eq!(
        f.viewer.subscribe_conversation(
            select(&second, Some("another cursor")),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    let second_request =
        String::from_utf8_lossy(REPLIES_FIRST).replace("PRRT_fixture_1", "PRRT_fixture_2");
    assert_post(
        &f.wire.0.borrow().sent[3].1,
        "reviewThreadReplies",
        second_request.as_bytes(),
    );

    let second_completion = reply(&mut f, 3, 200, REPLIES).pop().unwrap();
    assert_eq!(second_completion.subscription, second_subscriber);
    assert_eq!(
        reply_page(apply(&mut f, second_completion).unwrap(), &second)
            .nodes
            .len(),
        2
    );

    f.viewer.cancel_conversation(coalesced, &mut f.reads);
    f.viewer.cancel_conversation(original, &mut f.reads);
    assert!(f.wire.0.borrow().cancelled.is_empty());
    let mut replies = reply(&mut f, 2, 200, REPLIES);
    assert_eq!(replies.len(), 1);
    let completion = replies.pop().unwrap();
    assert_eq!(completion.subscription, coalesced);
    let wrong_viewer = Completion {
        subscription: completion.subscription,
        scope: completion.scope,
        result: completion.result.clone(),
    };
    assert_eq!(
        apply(&mut f, wrong_viewer),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    assert_eq!(
        reply_page(
            peer.complete_conversation(completion, scope(&f.catalog), &mut f.reads, &Fields)
                .unwrap(),
            peer_ref
        )
        .nodes
        .len(),
        2
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 4);
}

#[test]
fn failed_refresh_preserves_threads_and_applied_refresh_retires_only_omitted_replies() {
    let mut f = Fixture::new();
    let [first, second] = seed(&mut f);
    subscribe(&mut f, select(&second, None));
    subscribe(&mut f, FIRST_THREADS);
    let failed = r#"{"data":null,"errors":[{"message":"timeline denied"}]}"#;
    assert_eq!(
        last(&mut f, failed),
        Err(ViewerReadError::GraphQl(vec!["timeline denied".into()]))
    );
    assert_eq!(
        reply_page(finish(&mut f, 1, 200, REPLIES).unwrap(), &second)
            .nodes
            .len(),
        2
    );
    assert!(f.wire.0.borrow().cancelled.is_empty());

    subscribe(&mut f, select(&second, None));
    let held = reply(&mut f, 3, 200, b"retired reply must not decode")
        .pop()
        .unwrap();
    subscribe(&mut f, select(&first, Some(REPLY_CURSOR)));
    subscribe(&mut f, FIRST_THREADS);
    let refreshed = thread_page(last(&mut f, only_first_thread()).unwrap());
    assert_eq!(refreshed.nodes[0].reference, first);
    assert!(refreshed.nodes[0].is_resolved);
    // Receiving a single page doesn't imply the caller applied its refresh.
    f.viewer
        .synchronize_conversation_thread(&second, scope(&f.catalog), &mut f.reads)
        .unwrap();
    f.viewer
        .retain_conversation_threads(&[first.clone()], scope(&f.catalog), &mut f.reads)
        .unwrap();
    assert_eq!(
        apply(&mut f, held),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    assert_eq!(
        f.viewer
            .synchronize_conversation_thread(&second, scope(&f.catalog), &mut f.reads),
        Err(ViewerError::UnknownThread)
    );
    assert_eq!(
        reply_page(finish(&mut f, 4, 200, REPLIES).unwrap(), &first)
            .nodes
            .len(),
        2
    );
    let [first_again, second_again] = seed(&mut f);
    assert_eq!(first, first_again);
    assert_eq!(second.id(), second_again.id());
    assert_ne!(second, second_again);
    assert_eq!(
        f.viewer
            .retain_conversation_threads(&[second], scope(&f.catalog), &mut f.reads),
        Err(ViewerError::UnknownThread)
    );
    f.viewer
        .synchronize_conversation_thread(&first_again, scope(&f.catalog), &mut f.reads)
        .unwrap();
    assert_eq!(f.wire.0.borrow().sent.len(), 7);
}

#[test]
fn thread_and_reply_cursor_errors_missing_node_and_partial_data_fail_as_a_page() {
    let mut f = Fixture::new();
    let [first, _] = seed(&mut f);
    subscribe(
        &mut f,
        ViewerConversationRead::Threads {
            after: Some("thread-next"),
        },
    );
    assert_eq!(
        last(&mut f, THREADS),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    subscribe(&mut f, FIRST_THREADS);
    let bad_nested = String::from_utf8_lossy(THREADS).replace(r#"reply/π+\"cursor\""#, "");
    assert_eq!(
        last(&mut f, bad_nested),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    for (body, error) in [
        (
            r#"{"data":{"node":null}}"#.into(),
            ViewerReadError::MissingPullRequest,
        ),
        (
            String::from_utf8_lossy(REPLIES).replace(
                r#""hasNextPage": false, "endCursor": "terminal""#,
                r#""hasNextPage":true,"endCursor":"reply/π+\"cursor\"""#,
            ),
            ViewerReadError::Viewer(ViewerError::InvalidCursor),
        ),
        (
            String::from_utf8_lossy(REPLIES).replace(
                r#""data":"#,
                r#""errors":[{"message":"reply is inaccessible"}],"data":"#,
            ),
            ViewerReadError::GraphQl(vec!["reply is inaccessible".into()]),
        ),
    ] {
        subscribe(&mut f, select(&first, Some(REPLY_CURSOR)));
        assert_eq!(last(&mut f, body), Err(error));
    }
    subscribe(&mut f, select(&first, Some(REPLY_CURSOR)));
    assert_eq!(
        reply_page(last(&mut f, REPLIES).unwrap(), &first)
            .nodes
            .len(),
        2
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 7);
}

#[test]
fn review_replies_are_fenced_on_checkpoint_and_lease_replacement() {
    for replace_lease in [false, true] {
        let mut f = Fixture::new();
        let [first, second] = seed(&mut f);
        subscribe(&mut f, select(&first, None));
        let held = reply(&mut f, 1, 200, b"retired reply must not decode")
            .pop()
            .unwrap();
        subscribe(&mut f, select(&second, None));
        let expected = if replace_lease {
            f.reads
                .install_credentials(CredentialScope {
                    lease: LeaseId(10),
                    ..CREDENTIALS
                })
                .unwrap();
            ViewerError::Retired
        } else {
            publish_head(&mut f.catalog, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
            ViewerError::Dashboard(CatalogError::StaleReference)
        };
        assert_eq!(apply(&mut f, held), Err(ViewerReadError::Viewer(expected)));
        assert_eq!(
            f.wire.0.borrow().cancelled.as_slice(),
            &[f.wire.0.borrow().sent[2].0]
        );
        assert!(reply(&mut f, 2, 200, REPLIES).is_empty());
        assert_eq!(
            f.viewer.subscribe_conversation(
                select(&first, None),
                scope(&f.catalog),
                &f.endpoints,
                &mut f.reads
            ),
            Err(ViewerReadError::Viewer(ViewerError::Retired))
        );
        assert_eq!(f.wire.0.borrow().sent.len(), 3);
    }
}
