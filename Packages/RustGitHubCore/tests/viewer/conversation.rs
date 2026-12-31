use super::*;
use gh_rust_github_core::dashboard_details::{DashboardScope, DetailFields, DetailUrlParts};
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "fresh_reads.rs"]
mod fresh_reads;
#[path = "leaf_reads.rs"]
mod leaf_reads;
#[path = "metadata.rs"]
mod metadata;
#[path = "threads.rs"]
mod threads;

const SUMMARY_REQUEST: &[u8] = include_bytes!("../fixtures/viewer/summary-read.request.json");
const ACTIVITY_FIRST_REQUEST: &[u8] =
    include_bytes!("../fixtures/viewer/activity-first.request.json");
const ACTIVITY_NEXT_REQUEST: &[u8] =
    include_bytes!("../fixtures/viewer/activity-next.request.json");
const SUMMARY_RESPONSE: &[u8] = include_bytes!("../fixtures/viewer/summary.response.json");
const ACTIVITY_RESPONSE: &[u8] = include_bytes!("../fixtures/viewer/activity-first.response.json");
const NEXT: &str = "activity/π+\"cursor\"";
const FIRST: ViewerConversationRead<'static> = ViewerConversationRead::Activity { after: None };

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        value.starts_with("https://").then(|| value.to_owned())
    }

    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }

    fn date(&self, value: &str) -> Option<SystemTime> {
        let clock = value.strip_prefix("2026-10-10T00:00:")?.strip_suffix('Z')?;
        let (seconds, millis) = clock.split_once('.').unwrap_or((clock, "000"));
        Some(
            UNIX_EPOCH
                + Duration::from_secs(seconds.parse().ok()?)
                + Duration::from_millis(millis.parse().ok()?),
        )
    }
}

fn scope(catalog: &DashboardCatalog) -> DashboardScope<'_> {
    DashboardScope {
        catalog,
        generation: GENERATION,
    }
}

fn subscribe(f: &mut Fixture, selection: ViewerConversationRead<'_>) -> Subscription {
    f.viewer
        .subscribe_conversation(selection, scope(&f.catalog), &f.endpoints, &mut f.reads)
        .unwrap()
}

fn reply(f: &mut Fixture, index: usize, status: u16, body: impl AsRef<[u8]>) -> Vec<Completion> {
    let attempt = f.wire.0.borrow().sent[index].0;
    f.reads
        .complete(attempt, Ok(response(status, body.as_ref())))
}

fn apply(f: &mut Fixture, reply: Completion) -> Result<ViewerConversationResult, ViewerReadError> {
    f.viewer
        .complete_conversation(reply, scope(&f.catalog), &mut f.reads, &Fields)
}

fn finish(
    f: &mut Fixture,
    index: usize,
    status: u16,
    body: impl AsRef<[u8]>,
) -> Result<ViewerConversationResult, ViewerReadError> {
    let mut replies = reply(f, index, status, body);
    assert_eq!(replies.len(), 1);
    apply(f, replies.pop().unwrap())
}

fn last(
    f: &mut Fixture,
    body: impl AsRef<[u8]>,
) -> Result<ViewerConversationResult, ViewerReadError> {
    let index = f.wire.0.borrow().sent.len() - 1;
    finish(f, index, 200, body)
}

fn activity(result: ViewerConversationResult) -> ViewerConnection<ViewerActivity> {
    let ViewerConversationResult::Activity(page) = result else {
        panic!("expected activity page")
    };
    page
}

fn summary(result: ViewerConversationResult) -> Box<ViewerSummary> {
    let ViewerConversationResult::Summary(summary) = result else {
        panic!("expected summary")
    };
    summary
}

#[test]
fn summary_and_activity_enter_on_demand_and_route_out_of_order() {
    let mut f = Fixture::new();
    f.viewer.set_files_visible(false);
    assert!(f.viewer.request_files().unwrap().is_none());
    assert!(f.viewer.request_patch(1).unwrap().is_none());
    assert!(f.wire.0.borrow().sent.is_empty());

    subscribe(&mut f, ViewerConversationRead::Summary);
    assert_eq!(f.wire.0.borrow().sent.len(), 1);
    assert_post(
        &f.wire.0.borrow().sent[0].1,
        "pullRequestSummary",
        SUMMARY_REQUEST,
    );
    subscribe(&mut f, FIRST);
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        "pullRequestActivity",
        ACTIVITY_FIRST_REQUEST,
    );
    let page = activity(finish(&mut f, 1, 200, ACTIVITY_RESPONSE).unwrap());
    assert_eq!(
        page.nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ["C1", "R1", "OID1", "OID2", "E1"]
    );
    assert_eq!(page.page_info.next_cursor(None).unwrap(), Some(NEXT));
    let [comment, review, commit, linked_commit, event] = page.nodes.as_slice() else {
        unreachable!()
    };
    assert!(comment.can_edit());
    assert!(comment.can_delete());
    assert_eq!(comment.body_html.as_deref(), Some("<p>First</p>"));
    assert_eq!(comment.last_edited_at, Fields.date("2026-10-10T00:00:04Z"));
    assert_eq!(comment.viewer_can_react, Some(true));
    assert_eq!(
        comment.reaction_groups,
        Some(vec![ViewerReaction {
            content: ViewerReactionContent::Heart,
            viewer_has_reacted: true,
            total_count: 2,
        }])
    );
    assert_eq!(
        review.created_at,
        Fields.date("2026-10-10T00:00:02Z").unwrap()
    );
    assert_eq!(review.body, "");
    assert_eq!(review.state.as_deref(), Some("COMMENTED"));
    assert_eq!(review.review_comment_count, Some(4));
    // A review without the right to change it.
    assert!(!review.can_edit() && !review.can_delete());
    assert_eq!(commit.body, "Update source");
    assert_eq!(commit.author.as_ref().unwrap().login, "Commit Author");
    assert_eq!(
        commit.author.as_ref().unwrap().avatar_url.as_deref(),
        Some("https://example.test/fallback-avatar")
    );
    assert_eq!(linked_commit.author.as_ref().unwrap().login, "test-author");
    assert_eq!(event.kind, "ReadyForReviewEvent");
    assert_eq!(event.author.as_ref().unwrap().login, "octo");
    assert_eq!(event.body, "");
    assert!(event.url.is_none());

    let value = summary(finish(&mut f, 0, 200, SUMMARY_RESPONSE).unwrap());
    assert_eq!(value.title, "Keep Conversation independent");
    assert_eq!(value.id.as_deref(), Some("PR_fixture"));
    assert_eq!(value.state, "OPEN");
    assert_eq!(value.head_ref_name, "feature");
    assert_eq!(value.base_ref_name, "main");
    assert_eq!(value.head_ref_oid.as_deref(), Some(HEAD));
    assert_eq!(value.base_ref_oid.as_deref(), Some("fixture-base"));
    assert_eq!(value.created_at, UNIX_EPOCH + Duration::from_millis(500));
    assert_eq!(value.locked, Some(false));
    assert_eq!(value.viewer_can_update, Some(true));
    assert_eq!(value.viewer_can_reopen, Some(false));
    assert_eq!(value.changed_files, Some(3));
    assert_eq!(value.commit_count, Some(13));
    assert_eq!(value.auto_merge_method, Some(ViewerMergeMethod::Squash));
    let repository = value.repository.unwrap();
    assert!(repository.can_write());
    assert!(repository.squash_merge_allowed);
    assert!(!repository.rebase_merge_allowed);
    let requests = value.review_requests.unwrap();
    assert_eq!(
        requests.page_info.end_cursor.as_deref(),
        Some("reviewers-next")
    );
    assert_eq!(
        requests
            .nodes
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["R1", "R2", "R3", "R4"]
    );
    assert_eq!(
        requests.nodes[0]
            .requested_reviewer
            .as_ref()
            .unwrap()
            .name
            .as_deref(),
        Some("Dev")
    );
    assert!(requests.nodes[1].is_team && requests.nodes[1].requested_reviewer.is_none());
    assert_eq!(
        requests.nodes[2]
            .requested_reviewer
            .as_ref()
            .unwrap()
            .actor
            .login,
        "review-bot"
    );
    assert!(!requests.nodes[3].is_team && requests.nodes[3].requested_reviewer.is_none());
    assert_eq!(f.wire.0.borrow().sent.len(), 2);
}

#[test]
fn a_review_that_the_viewer_may_update_can_be_edited_and_not_deleted() {
    let mut f = Fixture::new();
    subscribe(&mut f, FIRST);
    let response = String::from_utf8_lossy(ACTIVITY_RESPONSE).replace(
        r#""id":"R1","#,
        r#""id":"R1", "viewerCanUpdate":true, "lastEditedAt":"2026-10-10T00:00:04Z","#,
    );
    let page = activity(last(&mut f, response.as_bytes()).unwrap());
    let review = &page.nodes[1];
    assert!(review.can_edit() && !review.can_delete());
    assert_eq!(review.last_edited_at, Fields.date("2026-10-10T00:00:04Z"));
}

#[test]
fn activity_paging_preserves_prior_pages_and_retries_the_exact_opaque_cursor() {
    let mut f = Fixture::new();
    subscribe(&mut f, FIRST);
    let initial = activity(last(&mut f, ACTIVITY_RESPONSE).unwrap());
    let after = initial.page_info.next_cursor(None).unwrap();
    let next = ViewerConversationRead::Activity { after };
    assert_eq!(f.wire.0.borrow().sent.len(), 1);

    subscribe(&mut f, next);
    assert_post(
        &f.wire.0.borrow().sent[1].1,
        "pullRequestActivity",
        ACTIVITY_NEXT_REQUEST,
    );
    assert_eq!(
        last(&mut f, ACTIVITY_RESPONSE),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
    assert_eq!(initial.nodes.len(), 5);
    assert_eq!(f.wire.0.borrow().sent.len(), 2);
    subscribe(&mut f, next);
    let terminal = envelope(
        r#"{"timelineItems":{
        "nodes":[
            {"__typename":"ReopenedEvent","id":"E2","createdAt":"2026-10-10T00:00:01Z"},
            {"__typename":"ReadyForReviewEvent","id":"E1","createdAt":"2026-10-10T00:00:05Z"},
            {"__typename":"ClosedEvent","id":"E3","createdAt":"2026-10-10T00:00:03Z"}
        ],"pageInfo":{"hasNextPage":false,"endCursor":"terminal"}}}"#,
    );
    let final_page = activity(last(&mut f, terminal).unwrap());
    assert_post(
        &f.wire.0.borrow().sent[2].1,
        "pullRequestActivity",
        ACTIVITY_NEXT_REQUEST,
    );
    assert_eq!(
        final_page
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ["E2", "E1", "E3"]
    );
    assert_eq!(final_page.page_info.next_cursor(after).unwrap(), None);
    assert_eq!(final_page.page_info.end_cursor.as_deref(), Some("terminal"));
    assert_eq!(f.wire.0.borrow().sent.len(), 3);
}

#[test]
fn partial_graphql_errors_and_malformed_pages_do_not_publish_nodes() {
    let mut f = Fixture::new();
    let partial = String::from_utf8_lossy(ACTIVITY_RESPONSE).replace(
        r#""data":"#,
        r#""errors":[{"message":"  Actor is unavailable  "}],"data":"#,
    );
    for (body, error) in [
        (
            partial,
            ViewerReadError::GraphQl(vec!["Actor is unavailable".into()]),
        ),
        (envelope("null"), ViewerReadError::MissingPullRequest),
        (
            envelope(r#"{"timelineItems":{"nodes":[],"pageInfo":{"hasNextPage":true}}}"#),
            ViewerReadError::Viewer(ViewerError::InvalidCursor),
        ),
        (
            String::from_utf8_lossy(ACTIVITY_RESPONSE).replace("HEART", "OTHER"),
            ViewerReadError::InvalidField("content"),
        ),
        (
            envelope(&format!(
                r#"{{"timelineItems":{{"nodes":[{}],"pageInfo":{{"hasNextPage":false}}}}}}"#,
                vec!["null"; 51].join(",")
            )),
            ViewerReadError::InvalidField("nodes"),
        ),
    ] {
        subscribe(&mut f, FIRST);
        assert_eq!(last(&mut f, body), Err(error));
    }
    subscribe(&mut f, ViewerConversationRead::Summary);
    let bad_date =
        String::from_utf8_lossy(SUMMARY_RESPONSE).replace("2026-10-10T00:00:00.500Z", "not-a-date");
    assert_eq!(
        last(&mut f, bad_date),
        Err(ViewerReadError::InvalidField("createdAt"))
    );
    subscribe(&mut f, ViewerConversationRead::Summary);
    assert_eq!(
        finish(&mut f, 6, 403, b"denied"),
        Err(ViewerReadError::Read(ReadError::HttpStatus(403)))
    );
    subscribe(&mut f, FIRST);
    assert!(matches!(
        last(&mut f, ACTIVITY_RESPONSE),
        Ok(ViewerConversationResult::Activity(_))
    ));
    assert_eq!(f.wire.0.borrow().sent.len(), 8);
}

fn publish_head(catalog: &mut DashboardCatalog, head: &str) -> DashboardReference {
    let mut listing = catalog
        .begin(
            GENERATION,
            ListingCategory::Authored,
            Origin::new("https", "fixture.invalid", None),
            "/graphql",
            50,
        )
        .unwrap();
    listing
        .accept_page(SearchPage {
            issue_count: 1,
            has_next_page: false,
            end_cursor: None,
            nodes: &[SearchNode::PullRequest(PullRequestNode {
                repository: Some("fixture/project"),
                number: Some(1),
                title: Some("Refreshed title"),
                url: Some("https://fixture.invalid/pull/1"),
                author: Some("reviewer"),
                is_draft: Some(false),
                updated_at: Some("2026-10-10T00:00:00Z"),
                head: Some(head),
                ..PullRequestNode::default()
            })],
            access: &[],
        })
        .unwrap();
    catalog.publish(listing).unwrap().rows[0]
        .reference
        .clone()
        .unwrap()
}

#[test]
fn conversation_requires_the_exact_dashboard_checkpoint_before_send_and_publish() {
    let mut f = Fixture::new();
    let original = publish_head(&mut f.catalog, HEAD);
    subscribe(&mut f, ViewerConversationRead::Summary);
    let same_checkpoint = publish_head(&mut f.catalog, HEAD);
    assert_eq!(same_checkpoint, original);
    assert!(matches!(
        last(&mut f, SUMMARY_RESPONSE),
        Ok(ViewerConversationResult::Summary(_))
    ));

    subscribe(&mut f, FIRST);
    subscribe(&mut f, ViewerConversationRead::Summary);
    let held = reply(&mut f, 1, 200, b"body must never decode")
        .pop()
        .unwrap();
    let changed = publish_head(&mut f.catalog, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    assert_ne!(changed, original);
    assert_eq!(
        apply(&mut f, held),
        Err(ViewerReadError::Viewer(ViewerError::Dashboard(
            CatalogError::StaleReference
        )))
    );
    assert_eq!(
        f.wire.0.borrow().cancelled.as_slice(),
        &[f.wire.0.borrow().sent[2].0]
    );
    assert!(reply(&mut f, 2, 200, SUMMARY_RESPONSE).is_empty());
    assert_eq!(
        f.viewer
            .subscribe_conversation(FIRST, scope(&f.catalog), &f.endpoints, &mut f.reads),
        Err(ViewerReadError::Viewer(ViewerError::Retired))
    );

    let mut reopened =
        ViewerReads::from_dashboard(&f.catalog, GENERATION, &changed, &f.reads).unwrap();
    let new_account_configuration = DashboardScope {
        catalog: &f.catalog,
        generation: DashboardGeneration {
            epoch: GENERATION.epoch + 1,
            ..GENERATION
        },
    };
    assert_eq!(
        reopened.subscribe_conversation(
            FIRST,
            new_account_configuration,
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::Retired))
    );
    assert_eq!(f.wire.0.borrow().sent.len(), 3);
}

#[test]
fn coalesced_conversation_subscribers_are_peer_local_and_lease_replacement_fences_replies() {
    let mut f = Fixture::new();
    let origin = publish_head(&mut f.catalog, HEAD);
    let mut peer = ViewerReads::from_dashboard(&f.catalog, GENERATION, &origin, &f.reads).unwrap();
    let local = subscribe(&mut f, FIRST);
    let remote = peer
        .subscribe_conversation(FIRST, scope(&f.catalog), &f.endpoints, &mut f.reads)
        .unwrap();
    assert_ne!(local, remote);
    assert_eq!(f.wire.0.borrow().sent.len(), 1);
    f.viewer.cancel_conversation(remote, &mut f.reads);
    f.viewer.cancel_conversation(local, &mut f.reads);
    assert!(f.wire.0.borrow().cancelled.is_empty());
    let mut replies = reply(&mut f, 0, 200, ACTIVITY_RESPONSE);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].subscription, remote);
    let completion = replies.pop().unwrap();
    let misrouted = Completion {
        subscription: completion.subscription,
        scope: completion.scope,
        result: completion.result.clone(),
    };
    assert_eq!(
        apply(&mut f, misrouted),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
    assert!(matches!(
        peer.complete_conversation(completion, scope(&f.catalog), &mut f.reads, &Fields),
        Ok(ViewerConversationResult::Activity(_))
    ));

    subscribe(&mut f, ViewerConversationRead::Summary);
    let held = reply(&mut f, 1, 200, b"body must never decode")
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
    assert_eq!(f.wire.0.borrow().sent.len(), 2);
}
