use super::*;
use gh_rust_github_core::{
    viewer::{ViewerActor, ViewerConnection, ViewerPageInfo, ViewerReviewRequest, ViewerReviewer},
    viewer_writes::{
        ReviewersAdmission, ReviewersCommand, ReviewersDispatch, ReviewersFailure,
        ReviewersOutcome, ReviewersPreflight, ReviewersSubmission, ReviewersUpdate, TextChange,
        TextCommand, ViewerWriteAdmissionError,
    },
};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const READ: &str = include_str!("../fixtures/viewer/summary.request.json");
const POST: &str = include_str!("../fixtures/viewer_writes/request-reviewers.request.json");
const ACK: &str = include_str!("../fixtures/viewer_writes/request-reviewers.response.json");
const CHOICES: &[&str] = &["Z/Cafe\u{301}", "U1", "a\"user", "B1"];

#[test]
fn reviewers_pin_exact_swift_union_payload_and_typed_connection() {
    let mut f = Fixture::new();
    let sent = start(&mut f, COMMAND, CHOICES, SUMMARY);
    assert_eq!(f.last_request_body(), READ);
    assert_eq!(
        f.wire.0.borrow()[0].1.operation,
        "pullRequestWritePreflight"
    );
    let post = f.posts.last().unwrap();
    assert_eq!(post.body, POST.trim_end().as_bytes());
    assert_eq!(post.command_id, COMMAND);
    assert_eq!(post.operation, "requestPullRequestReviewers");
    assert_eq!(post.scope, f.viewer.scope());
    assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
    assert!(post.origin == f.endpoints.graphql_origin);
    assert_eq!(post.target, f.endpoints.graphql_target);

    let expected = ReviewersUpdate {
        id: "PR_fixture".into(),
        review_requests: ViewerConnection {
            page_info: ViewerPageInfo {
                has_next_page: true,
                end_cursor: Some("partial-reviewers".into()),
            },
            nodes: vec![
                ViewerReviewRequest {
                    id: "R1".into(),
                    is_team: false,
                    team: None,
                    as_code_owner: None,
                    requested_reviewer: Some(ViewerReviewer {
                        id: "U1".into(),
                        name: Some("Dev".into()),
                        actor: ViewerActor {
                            login: "reviewer".into(),
                            avatar_url: Some("https://github.com/avatar.jpg".into()),
                            url: Some("https://github.com/reviewer".into()),
                        },
                    }),
                },
                ViewerReviewRequest {
                    id: "R2".into(),
                    is_team: true,
                    team: None,
                    as_code_owner: None,
                    requested_reviewer: None,
                },
                ViewerReviewRequest {
                    id: "R3".into(),
                    is_team: false,
                    team: None,
                    as_code_owner: None,
                    requested_reviewer: Some(ViewerReviewer {
                        id: "B1".into(),
                        name: None,
                        actor: ViewerActor {
                            login: "review-bot".into(),
                            avatar_url: None,
                            url: None,
                        },
                    }),
                },
                ViewerReviewRequest {
                    id: "R4".into(),
                    is_team: false,
                    team: None,
                    as_code_owner: None,
                    requested_reviewer: None,
                },
            ],
        },
    };
    // A paginated same-node payload need not show every new reviewer immediately.
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, ACK)), VIEWER),
        ReviewersOutcome::Confirmed(expected)
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 1);
}

#[test]
fn rejects_empty_or_canonically_duplicate_selections_without_http() {
    let mut f = Fixture::new();
    for selected in [
        &[][..],
        &[""],
        &["Some", ""],
        &["U1", "U1"],
        &["Café", "Cafe\u{301}"],
    ] {
        assert_eq!(
            begin(&mut f, COMMAND, selected).preflight.err(),
            Some(ReviewersFailure::InvalidSelection)
        );
    }
    assert!(f.wire.0.borrow().is_empty());
    assert!(f.posts.is_empty());
    let sent = start(&mut f, COMMAND, &["U1", "u1", " "], SUMMARY);
    let post = String::from_utf8_lossy(&f.posts.last().unwrap().body);
    assert!(post.ends_with(r#""users":["u1"," "]}}"#));
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewersOutcome::Uncertain {
            command_id: COMMAND
        }
    );
}

#[test]
fn noop_keeps_the_existing_connection_only_after_fresh_triage_permission() {
    let mut f = Fixture::new();
    let summary = SUMMARY.replace(r#""id":"U1""#, r#""id":"Café""#);
    let selected = &["Cafe\u{301}", "B1"];
    for (index, current) in [
        summary.replace("MAINTAIN", "READ"),
        summary.replace(r#""isArchived": false"#, r#""isArchived": true"#),
        summary.replace(r#""id": "PR_fixture""#, r#""id": null"#),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, COMMAND + index as u128, selected)
            .preflight
            .unwrap();
        let reply = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, reply, VIEWER).err(),
            Some(ReviewersFailure::Unavailable)
        );
    }

    let preflight = begin(&mut f, COMMAND + 3, selected).preflight.unwrap();
    let triage = summary
        .replace("MAINTAIN", "TRIAGE")
        .replace(r#""viewerCanUpdate": true"#, r#""viewerCanUpdate": false"#);
    let reply = f.last_reply(200, &triage);
    let ReviewersDispatch::AlreadyApplied(update) =
        submit(&mut f, preflight, reply, VIEWER).unwrap()
    else {
        panic!("the reviewers are already requested")
    };
    assert_eq!(update.id, "PR_fixture");
    let requests = update.review_requests;
    assert_eq!(requests.nodes.len(), 4);
    assert_eq!(
        requests.nodes[0].requested_reviewer.as_ref().unwrap().id,
        "Café"
    );
    assert!(requests.nodes[1].is_team);
    assert_eq!(
        requests.page_info.end_cursor.as_deref(),
        Some("reviewers-next")
    );
    assert!(f.posts.is_empty());

    let no_connection = SUMMARY.replace(
        &SUMMARY[SUMMARY.find("{\n      \"pageInfo\"").unwrap()
            ..SUMMARY.find(",\n    \"commits\"").unwrap()],
        "null",
    );
    let sent = start(&mut f, COMMAND + 4, selected, &no_connection);
    let post = String::from_utf8_lossy(&f.posts.last().unwrap().body);
    assert!(post.ends_with("\"users\":[\"Cafe\u{301}\",\"B1\"]}}"));
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewersOutcome::Uncertain {
            command_id: COMMAND + 4
        }
    );
}

#[test]
fn only_the_old_node_with_a_required_connection_can_confirm() {
    let mut f = Fixture::new();
    let wrong = ACK.replace("PR_fixture", "PR_elsewhere");
    let invalid = ACK.replace(r#""hasNextPage": true"#, r#""hasNextPage": null"#);
    let nested = envelope_error(
        ACK,
        "FORBIDDEN",
        r#"["requestReviews","pullRequest","reviewRequests"]"#,
    );
    for (index, reply) in [
        Err(TransportFailure),
        Ok(response(200, &wrong)),
        Ok(response(200, &invalid)),
        Ok(response(200, &nested)),
        Ok(response(200, r#"{"data":{"requestReviews":{"pullRequest":{"id":"PR_fixture"}}}}"#)),
        Ok(response(200, r#"{"data":{"requestReviews":{"pullRequest":{"id":"PR_fixture","reviewRequests":null}}}}"#)),
    ].into_iter().enumerate() {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, id, CHOICES, SUMMARY);
        assert_eq!(finish(&mut f, sent, reply, VIEWER), ReviewersOutcome::Uncertain { command_id: id });
        assert_eq!(begin(&mut f, id, CHOICES).preflight.err(), Some(ReviewersFailure::Admission(ViewerWriteAdmissionError::DuplicateCommand)));
    }
    let sent = start(&mut f, COMMAND + 6, CHOICES, SUMMARY);
    let denied = envelope_error(
        r#"{"data":{"requestReviews":null}}"#,
        "FORBIDDEN",
        r#"["requestReviews"]"#,
    );
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &denied)), VIEWER),
        ReviewersOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );

    let canonical = SUMMARY.replace("PR_fixture", "PR_Café");
    let sent = start(&mut f, COMMAND + 7, CHOICES, &canonical);
    let ack = ACK.replace("PR_fixture", "PR_Cafe\u{301}");
    let ReviewersOutcome::Confirmed(update) = finish(&mut f, sent, Ok(response(200, &ack)), VIEWER)
    else {
        panic!("same node after canonical comparison")
    };
    assert_eq!(update.id, "PR_Cafe\u{301}");
    assert_eq!(f.posts.len(), 8);
    assert_eq!(f.wire.0.borrow().len(), 8);
}

#[test]
fn the_shared_preflight_and_post_are_bound_to_the_original_viewer() {
    let mut f = Fixture::new();
    let first = begin(&mut f, COMMAND, CHOICES).preflight.unwrap();
    let held = f.wire.0.borrow()[0].1.clone();
    let mut ordinary = held;
    ordinary.operation = "pullRequestSummary".into();
    let ordinary = f.reads.subscribe(f.viewer.scope(), ordinary).unwrap();
    let text = f.writes.begin_text_edit(
        TextCommand {
            id: COMMAND + 1,
            change: TextChange::DescriptionTask {
                offset: 3,
                checked: true,
                expected_body: "- [ ] text".into(),
            },
        },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    );
    assert_cancelled(text.invalidated, first.subscription());
    let admission = begin(&mut f, COMMAND + 2, CHOICES);
    assert_cancelled(
        admission.invalidated,
        text.preflight.unwrap().subscription(),
    );
    assert_eq!(f.reply_at(1, 200, SUMMARY).subscription, ordinary);
    let reply = f.last_reply(200, SUMMARY);
    assert_eq!(
        submit(&mut f, admission.preflight.unwrap(), reply, VIEWER + 1).err(),
        Some(ReviewersFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert!(f.posts.is_empty());

    let sent = start(&mut f, COMMAND + 3, CHOICES, SUMMARY);
    assert_eq!(
        f.begin(command(COMMAND + 3, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    f.replace_lease();
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, ACK)), VIEWER),
        ReviewersOutcome::Uncertain {
            command_id: COMMAND + 3
        }
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 5);
}

// Test double for Foundation's canonical normalization in the signed host.
fn normalize(id: &str) -> String {
    id.replace("e\u{301}", "é")
}

fn begin(f: &mut Fixture, id: u128, selected: &[&str]) -> ReviewersAdmission {
    f.writes.begin_reviewers(
        ReviewersCommand {
            id,
            user_ids: selected.iter().map(|id| (*id).into()).collect(),
        },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
        &normalize,
    )
}

fn start(f: &mut Fixture, id: u128, selected: &[&str], current: &str) -> ReviewersSubmission {
    let preflight = begin(f, id, selected).preflight.unwrap();
    let reply = f.last_reply(200, current);
    let ReviewersDispatch::Submitted(sent) = submit(f, preflight, reply, VIEWER).unwrap() else {
        panic!("expected one reviewer POST")
    };
    sent
}

fn submit(
    f: &mut Fixture,
    preflight: ReviewersPreflight,
    reply: Completion,
    viewer_id: u128,
) -> Result<ReviewersDispatch, ReviewersFailure> {
    preflight.submit(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &SummaryFields,
        &normalize,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: ReviewersSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> ReviewersOutcome {
    sent.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &SummaryFields,
        &normalize,
    )
}
