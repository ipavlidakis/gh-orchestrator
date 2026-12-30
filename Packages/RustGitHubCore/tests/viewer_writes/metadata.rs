use super::*;
use gh_rust_github_core::viewer::{ViewerReadError, ViewerScope};
use gh_rust_github_core::viewer_writes::{
    MetadataAdmission, MetadataChange, MetadataCommand, MetadataDispatch, MetadataFailure,
    MetadataMutation, MetadataNext, MetadataOutcome, MetadataReadback, MetadataSubmission,
    MetadataUpdate, ViewerWriteRejection,
};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const REQUESTS: &str = include_str!("../fixtures/viewer/review-requests.response.json");
const ITEMS: &str = include_str!("../fixtures/viewer/project-items.response.json");
const PERMISSION: &str = r#"{"id": "PR_fixture", "isArchived": false, "repository": {"mergeCommitAllowed":true,"squashMergeAllowed":true,"rebaseMergeAllowed":true,"autoMergeAllowed":true,"viewerPermission":"TRIAGE"},"#;
const NO_SCOPE: &str = r#"{"errors":[{"type":"INSUFFICIENT_SCOPES","locations":[{"line":1,"column":1}],"message":"Your token has not been granted the required scopes."}]}"#;

fn requests() -> String {
    REQUESTS.replace(r#"{"id": "PR_fixture","#, PERMISSION)
}

fn items() -> String {
    let node = r#""node":{"id":"P9","title":"New","url":"https://example.test/9","closed":false,"viewerCanUpdate":true}"#;
    ITEMS.replacen(r#""data": {"#, &format!(r#""data": {{{node},"#), 1)
}

fn ids(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

fn assignees(values: &[&str]) -> MetadataChange {
    MetadataChange::Assignees {
        ids: ids(values),
        expected: ids(&["B1", "U1"]),
    }
}

fn labels(values: &[&str]) -> MetadataChange {
    MetadataChange::Labels {
        ids: ids(values),
        expected: ids(&["L1"]),
    }
}

fn milestone(id: Option<&str>) -> MetadataChange {
    MetadataChange::Milestone {
        id: id.map(str::to_owned),
        expected: Some("M1".into()),
    }
}

fn reviewers(users: &[&str], teams: &[&str], remove: &[&str]) -> MetadataChange {
    MetadataChange::Reviewers {
        add_users: ids(users),
        add_teams: ids(teams),
        remove: ids(remove),
    }
}

fn add_project(project: &str) -> MetadataChange {
    MetadataChange::AddProject {
        project: project.into(),
    }
}

fn remove_project() -> MetadataChange {
    MetadataChange::RemoveProject {
        project: "P1".into(),
        item: "I1".into(),
    }
}

fn status(option: Option<&str>) -> MetadataChange {
    MetadataChange::ProjectStatus {
        project: "P1".into(),
        item: "I1".into(),
        option: option.map(str::to_owned),
        expected: Some("todo".into()),
    }
}

/// Each change, the preflight reply it needs, its operation and its exact input.
fn cases() -> Vec<(
    MetadataChange,
    String,
    &'static str,
    &'static str,
    &'static str,
)> {
    vec![
        (
            assignees(&["B1", "U2"]),
            SUMMARY.into(),
            "setPullRequestAssignees",
            "replaceActorsForAssignable(input: $input)",
            r#"{"actorIds":["B1","U2"],"assignableId":"PR_fixture"}"#,
        ),
        (
            labels(&[]),
            SUMMARY.into(),
            "setPullRequestLabels",
            "updatePullRequest(input: $input)",
            r#"{"labelIds":[],"pullRequestId":"PR_fixture"}"#,
        ),
        (
            milestone(Some("M2")),
            SUMMARY.into(),
            "setPullRequestMilestone",
            "updatePullRequest(input: $input)",
            r#"{"milestoneId":"M2","pullRequestId":"PR_fixture"}"#,
        ),
        (
            milestone(None),
            SUMMARY.into(),
            "setPullRequestMilestone",
            "updatePullRequest(input: $input)",
            r#"{"milestoneId":null,"pullRequestId":"PR_fixture"}"#,
        ),
        // An addition leaves the current requests to GitHub.
        (
            reviewers(&["U1", "U2"], &["T2"], &["gone"]),
            requests(),
            "updatePullRequestReviewers",
            "requestReviews(input: $input)",
            r#"{"botIds":[],"pullRequestId":"PR_fixture","teamIds":["T2"],"union":true,"userIds":["U2"]}"#,
        ),
        // A removal names every request that stays, including one the user never saw.
        (
            reviewers(&["U2"], &[], &["U1"]),
            requests(),
            "updatePullRequestReviewers",
            "requestReviews(input: $input)",
            r#"{"botIds":["B1"],"pullRequestId":"PR_fixture","teamIds":["T1"],"union":false,"userIds":["U2"]}"#,
        ),
        (
            add_project("P9"),
            items(),
            "addPullRequestToProject",
            "addProjectV2ItemById(input: $input)",
            r#"{"contentId":"PR_fixture","projectId":"P9"}"#,
        ),
        (
            remove_project(),
            items(),
            "removePullRequestFromProject",
            "deleteProjectV2Item(input: $input)",
            r#"{"itemId":"I1","projectId":"P1"}"#,
        ),
        (
            status(Some("done")),
            items(),
            "setPullRequestProjectStatus",
            "updateProjectV2ItemFieldValue(input: $input)",
            r#"{"fieldId":"F1","itemId":"I1","projectId":"P1","value":{"singleSelectOptionId":"done"}}"#,
        ),
        (
            status(None),
            items(),
            "setPullRequestProjectStatus",
            "clearProjectV2ItemFieldValue(input: $input)",
            r#"{"fieldId":"F1","itemId":"I1","projectId":"P1"}"#,
        ),
    ]
}

#[test]
fn every_change_reads_first_and_sends_one_exact_mutation() {
    let mut f = Fixture::new();
    for (index, (change, current, operation, mutation, input)) in cases().into_iter().enumerate() {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, id, change, &current);
        assert_eq!(f.posts.len(), index + 1);
        let post = f.posts.last().unwrap();
        assert_eq!((post.command_id, post.operation), (id, operation));
        assert_eq!(post.scope, f.viewer.scope());
        let body = String::from_utf8(post.body.clone()).unwrap();
        assert!(body.contains(mutation), "{body}");
        assert!(
            body.ends_with(&format!(r#""variables":{{"input":{input}}}}}"#)),
            "{body}"
        );
        drop(sent);
        assert_eq!(
            begin(&mut f, id, labels(&[])).preflight.err(),
            Some(MetadataFailure::Admission(
                gh_rust_github_core::viewer_writes::ViewerWriteAdmissionError::DuplicateCommand
            ))
        );
    }
}

#[test]
fn invalid_selections_send_nothing() {
    let mut f = Fixture::new();
    let eleven: Vec<_> = (0..11).map(|index| format!("U{index}")).collect();
    let eleven: Vec<_> = eleven.iter().map(String::as_str).collect();
    for change in [
        assignees(&eleven),
        labels(&["L2", "L2"]),
        labels(&[" "]),
        milestone(Some("")),
        reviewers(&[], &[], &[]),
        reviewers(&["U1"], &[], &["U1"]),
        add_project(""),
    ] {
        assert_eq!(
            begin(&mut f, COMMAND, change).preflight.err(),
            Some(MetadataFailure::InvalidSelection)
        );
    }
    assert!(f.wire.0.borrow().is_empty());
}

#[test]
fn a_current_value_is_confirmed_without_a_mutation() {
    let mut f = Fixture::new();
    let mut current = |change, body: &str| {
        let id = COMMAND + f.wire.0.borrow().len() as u128;
        let result = preflight(&mut f, id, change, body);
        let Ok(MetadataDispatch::AlreadyApplied(MetadataUpdate(json))) = result else {
            panic!("expected the current value")
        };
        json
    };
    let json = current(assignees(&["U1", "B1"]), SUMMARY);
    assert!(
        json.contains(r#""login":"review-bot""#) && json.contains(r#""progressPercentage":92.5"#)
    );
    // A second user made the same change, so the old baseline does not matter.
    current(
        MetadataChange::Labels {
            ids: ids(&["L1"]),
            expected: vec![],
        },
        SUMMARY,
    );
    current(milestone(Some("M1")), SUMMARY);
    let json = current(reviewers(&["U1"], &["T1"], &["gone"]), &requests());
    assert!(json.contains(r#""slug":"core""#));
    let json = current(add_project("P1"), &items());
    assert!(json.starts_with(r#"{"projectID":"P1","item":{"#));
    current(status(Some("todo")), &items());
    let removed = items().replace(r#""id":"I1""#, r#""id":"I7""#);
    let json = current(remove_project(), &removed);
    assert_eq!(json, r#"{"projectID":"P1","item":null}"#);
    assert!(f.posts.is_empty());
}

#[test]
fn stale_and_refused_changes_send_no_mutation() {
    use MetadataFailure::{Stale, Unavailable};
    let mut f = Fixture::new();
    let without = |name: &str| {
        SUMMARY.replace(
            &format!(r#""{name}": true"#),
            &format!(r#""{name}": false"#),
        )
    };
    let read = SUMMARY.replace("MAINTAIN", "READ");
    let archived = SUMMARY.replace(r#""isArchived": false"#, r#""isArchived": true"#);
    let more = SUMMARY.replace(r#""hasNextPage": false"#, r#""hasNextPage": true"#);
    let requests = requests();
    let items = items();
    for (index, (change, current, failure)) in [
        (
            assignees(&["U2"]),
            SUMMARY.replace(
                r#""id":"B1","login":"review-bot","avatarUrl""#,
                r#""id":"B9","login":"review-bot","avatarUrl""#,
            ),
            Stale,
        ),
        (
            labels(&["L2"]),
            SUMMARY.replace(r#""id":"L1""#, r#""id":"L9""#),
            Stale,
        ),
        (
            milestone(None),
            SUMMARY.replace(r#""id":"M1""#, r#""id":"M9""#),
            Stale,
        ),
        (
            status(Some("done")),
            items.replace(r#""optionId":"todo""#, r#""optionId":"other""#),
            Stale,
        ),
        // The option or the item no longer exists.
        (status(Some("gone")), items.clone(), Stale),
        (
            status(Some("done")),
            items.replace(r#""id":"I1""#, r#""id":"I7""#),
            Stale,
        ),
        (assignees(&["U2"]), without("viewerCanAssign"), Unavailable),
        (labels(&["L2"]), without("viewerCanLabel"), Unavailable),
        (labels(&["L2"]), archived, Unavailable),
        (labels(&["L2"]), more, Unavailable),
        (milestone(None), read, Unavailable),
        (
            reviewers(&["U2"], &[], &[]),
            requests.replace("TRIAGE", "READ"),
            Unavailable,
        ),
        (
            reviewers(&["U2"], &[], &["U1"]),
            requests.replace(r#""hasNextPage": false"#, r#""hasNextPage": true"#),
            Unavailable,
        ),
        // A request without a known node cannot be named again in a replacement.
        (
            reviewers(&[], &[], &["U1"]),
            requests.replace(r#""__typename":"Bot""#, r#""__typename":"Mannequin""#),
            Unavailable,
        ),
        (
            add_project("P9"),
            items.replace(
                r#""closed":false,"viewerCanUpdate":true}"#,
                r#""closed":false,"viewerCanUpdate":false}"#,
            ),
            Unavailable,
        ),
        (
            add_project("P9"),
            items.replace(
                r#""closed":false,"viewerCanUpdate":true}"#,
                r#""closed":true,"viewerCanUpdate":true}"#,
            ),
            Unavailable,
        ),
        (
            remove_project(),
            items.replace(r#""viewerCanUpdate":true"#, r#""viewerCanUpdate":false"#),
            Unavailable,
        ),
        (
            status(Some("done")),
            items.replace(r#""isArchived":false"#, r#""isArchived":true"#),
            Unavailable,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let result = preflight(&mut f, COMMAND + index as u128, change, &current);
        assert_eq!(result.err(), Some(failure), "case {index}");
    }
    assert!(f.posts.is_empty());
}

/// Adds one more node to the connection called `name`.
fn with_node(body: &str, name: &str, node: &str) -> String {
    let start = body.find(&format!("\"{name}\": {{")).unwrap();
    let nodes = start + body[start..].find("[").unwrap() + 1;
    format!("{}{node}, {}", &body[..nodes], &body[nodes..])
}

#[test]
fn a_hidden_value_stops_every_change_that_would_drop_it() {
    let mut f = Fixture::new();
    let requests = requests();
    let hidden = r#"{"id":"R9","asCodeOwner":false,"requestedReviewer":null}"#;
    for (index, (change, current)) in [
        (assignees(&["U2"]), with_node(SUMMARY, "assignees", "null")),
        // The query does not name every type that can be an assignee.
        (assignees(&["U2"]), with_node(SUMMARY, "assignees", "{}")),
        (
            assignees(&["U1", "B1"]),
            with_node(SUMMARY, "assignees", "null"),
        ),
        (labels(&["L2"]), with_node(SUMMARY, "labels", "null")),
        (
            reviewers(&[], &[], &["U1"]),
            with_node(&requests, "reviewRequests", "null"),
        ),
        (
            reviewers(&[], &[], &["U1"]),
            with_node(&requests, "reviewRequests", hidden),
        ),
        (
            reviewers(&[], &[], &["gone"]),
            with_node(&requests, "reviewRequests", "null"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let result = preflight(&mut f, COMMAND + index as u128, change, &current);
        assert_eq!(
            result.err(),
            Some(MetadataFailure::Unavailable),
            "case {index}"
        );
    }
    assert!(f.posts.is_empty());
    // A change that names no other value stays possible.
    start(
        &mut f,
        COMMAND + 10,
        milestone(None),
        &with_node(SUMMARY, "labels", "null"),
    );
    start(
        &mut f,
        COMMAND + 11,
        reviewers(&["U2"], &[], &[]),
        &with_node(&requests, "reviewRequests", "null"),
    );
    assert_eq!(f.posts.len(), 2);
}

#[test]
fn an_archived_repository_is_read_only() {
    let mut f = Fixture::new();
    let archived = |body: &str| {
        let role = body.find("\"viewerPermission\"").unwrap();
        format!("{}\"isArchived\": true, {}", &body[..role], &body[role..])
    };
    for (index, (change, current)) in [
        (assignees(&["U2"]), archived(SUMMARY)),
        (labels(&["L2"]), archived(SUMMARY)),
        (milestone(None), archived(SUMMARY)),
        (reviewers(&["U2"], &[], &[]), archived(&requests())),
    ]
    .into_iter()
    .enumerate()
    {
        let result = preflight(&mut f, COMMAND + index as u128, change, &current);
        assert_eq!(
            result.err(),
            Some(MetadataFailure::Unavailable),
            "case {index}"
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn a_payload_with_the_requested_value_confirms_it() {
    let mut f = Fixture::new();
    let node = pull_request(SUMMARY).replace(r#""id":"L1""#, r#""id":"L2""#);
    let sent = start(&mut f, COMMAND, labels(&["L2"]), SUMMARY);
    let update = confirmed(finish(
        &mut f,
        sent,
        Ok(response(
            200,
            &action(&format!(r#"{{"pullRequest":{node}}}"#)),
        )),
    ));
    assert!(update.contains(r#""id":"L2""#));

    // Code review assignment replaced the team with one of its members.
    let current = requests();
    let node = pull_request(&current);
    let sent = start(
        &mut f,
        COMMAND + 1,
        reviewers(&[], &["T2"], &[]),
        &requests(),
    );
    confirmed(finish(
        &mut f,
        sent,
        Ok(response(
            200,
            &action(&format!(r#"{{"pullRequest":{node}}}"#)),
        )),
    ));

    let item = |option: &str| {
        format!(
            r#"{{"id":"I1","isArchived":false,"fieldValueByName":{{"optionId":"{option}"}},"project":{{"id":"P1","title":"Roadmap","url":"https://example.test/p","closed":false,"viewerCanUpdate":true,"field":{{}}}}}}"#
        )
    };
    let sent = start(&mut f, COMMAND + 2, status(Some("done")), &items());
    let update = confirmed(finish(
        &mut f,
        sent,
        Ok(response(
            200,
            &action(&format!(r#"{{"item":{}}}"#, item("done"))),
        )),
    ));
    assert!(update.contains(r#""optionId":"done""#));
    let sent = start(&mut f, COMMAND + 3, remove_project(), &items());
    let update = confirmed(finish(
        &mut f,
        sent,
        Ok(response(200, &action(r#"{"deletedItemId":"I1"}"#))),
    ));
    assert_eq!(update, r#"{"projectID":"P1","item":null}"#);
    assert_eq!((f.posts.len(), f.wire.0.borrow().len()), (4, 4));
}

#[test]
fn an_uncertain_reply_reads_once_and_never_sends_again() {
    let mut f = Fixture::new();
    let applied = SUMMARY.replace(r#""id":"L1""#, r#""id":"L2""#);
    let team = requests().replace(r#""id":"U1""#, r#""id":"U9""#);
    let done = items().replace(r#""optionId":"todo""#, r#""optionId":"done""#);
    let gone = items().replace(r#""id":"I1""#, r#""id":"I7""#);
    let other_node = applied.replace("PR_fixture", "PR_other");
    let unchanged = action(&format!(r#"{{"pullRequest":{}}}"#, pull_request(SUMMARY)));
    let cases: Vec<(
        MetadataChange,
        String,
        Result<Response, TransportFailure>,
        String,
        bool,
    )> = vec![
        (
            labels(&["L2"]),
            SUMMARY.into(),
            Err(TransportFailure),
            applied.clone(),
            true,
        ),
        (
            labels(&["L2"]),
            SUMMARY.into(),
            Ok(response(502, "")),
            SUMMARY.into(),
            false,
        ),
        (
            labels(&["L2"]),
            SUMMARY.into(),
            Ok(response(200, &unchanged)),
            applied,
            true,
        ),
        (
            labels(&["L2"]),
            SUMMARY.into(),
            Err(TransportFailure),
            other_node,
            false,
        ),
        (
            reviewers(&[], &[], &["U1"]),
            requests(),
            Err(TransportFailure),
            team,
            true,
        ),
        (
            reviewers(&[], &["T2"], &[]),
            requests(),
            Err(TransportFailure),
            requests(),
            false,
        ),
        (
            status(Some("done")),
            items(),
            Err(TransportFailure),
            done,
            true,
        ),
        (remove_project(), items(), Err(TransportFailure), gone, true),
        (
            add_project("P9"),
            items(),
            Err(TransportFailure),
            items(),
            false,
        ),
        (
            labels(&["L2"]),
            SUMMARY.into(),
            Err(TransportFailure),
            "not json".into(),
            false,
        ),
    ];
    for (index, (change, current, reply, observed, is_confirmed)) in cases.into_iter().enumerate() {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, id, change, &current);
        let MetadataNext::Readback(readback) = finish(&mut f, sent, reply).next else {
            panic!("case {index} needs a readback")
        };
        let completion = f.last_reply(200, &observed);
        match read_back(&mut f, readback, completion) {
            MetadataOutcome::Confirmed(_) => assert!(is_confirmed, "case {index}"),
            MetadataOutcome::Uncertain { command_id } => {
                assert!(!is_confirmed, "case {index}");
                assert_eq!(command_id, id);
            }
            MetadataOutcome::Rejected(_) => panic!("case {index} cannot be definite"),
        }
        assert_eq!(
            (f.posts.len(), f.wire.0.borrow().len()),
            (index + 1, 2 * index + 2)
        );
    }
}

#[test]
fn a_missing_scope_is_distinct_before_and_after_the_mutation() {
    let mut f = Fixture::new();
    for (index, (change, scope)) in [
        (add_project("P9"), ViewerScope::Project),
        (reviewers(&["U2"], &[], &[]), ViewerScope::ReadOrg),
    ]
    .into_iter()
    .enumerate()
    {
        let result = preflight(&mut f, COMMAND + index as u128, change, NO_SCOPE);
        assert_eq!(
            result.err(),
            Some(MetadataFailure::Read(ViewerReadError::MissingScope(scope)))
        );
    }
    // read:project permits the preflight, but not the mutation.
    let sent = start(&mut f, COMMAND + 2, status(None), &items());
    let result = finish(&mut f, sent, Ok(response(200, NO_SCOPE)));
    assert_eq!(
        rejected(result),
        ViewerWriteRejection::MissingScope(ViewerScope::Project)
    );
    // Other metadata does not name a scope, and still works with this token.
    let sent = start(&mut f, COMMAND + 3, labels(&["L2"]), SUMMARY);
    let denied = envelope_error(r#"{"data":{"action":null}}"#, "FORBIDDEN", r#"["action"]"#);
    let result = finish(&mut f, sent, Ok(response(200, &denied)));
    assert_eq!(rejected(result), ViewerWriteRejection::GraphQlRejected);
    assert_eq!(f.wire.0.borrow().len(), 4);
}

#[test]
fn another_viewer_and_a_replaced_lease_cannot_use_the_write() {
    let mut f = Fixture::new();
    let first = begin(&mut f, COMMAND, labels(&["L2"]));
    let second = begin(&mut f, COMMAND + 1, milestone(None));
    assert_cancelled(second.invalidated, first.preflight.unwrap().subscription());
    let reply = f.last_reply(200, SUMMARY);
    let result = second.preflight.unwrap().submit(
        reply,
        context(&mut f.viewer, &f.catalog, VIEWER + 1),
        &mut f.reads,
        &SummaryFields,
        |post| f.posts.push(post),
    );
    assert!(matches!(result.err(), Some(MetadataFailure::Admission(_))));
    assert!(f.posts.is_empty());

    let sent = start(&mut f, COMMAND + 2, labels(&["L2"]), SUMMARY);
    f.replace_lease();
    let MetadataNext::Finished(MetadataOutcome::Uncertain { command_id }) =
        finish(&mut f, sent, Err(TransportFailure)).next
    else {
        panic!("a replaced lease cannot read back")
    };
    assert_eq!(command_id, COMMAND + 2);
}

fn begin(f: &mut Fixture, id: u128, change: MetadataChange) -> MetadataAdmission {
    f.writes.begin_metadata(
        MetadataCommand { id, change },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn preflight(
    f: &mut Fixture,
    id: u128,
    change: MetadataChange,
    current: &str,
) -> Result<MetadataDispatch, MetadataFailure> {
    let read = begin(f, id, change).preflight.unwrap();
    let reply = f.last_reply(200, current);
    read.submit(
        reply,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &mut f.reads,
        &SummaryFields,
        |post| f.posts.push(post),
    )
}

fn start(f: &mut Fixture, id: u128, change: MetadataChange, current: &str) -> MetadataSubmission {
    match preflight(f, id, change, current) {
        Ok(MetadataDispatch::Submitted(sent)) => sent,
        Ok(_) => panic!("expected a mutation"),
        Err(error) => panic!("expected a mutation, not {error:?}"),
    }
}

fn finish(
    f: &mut Fixture,
    sent: MetadataSubmission,
    reply: Result<Response, TransportFailure>,
) -> MetadataMutation {
    sent.finish(
        reply,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
        &SummaryFields,
    )
}

fn read_back(f: &mut Fixture, readback: MetadataReadback, reply: Completion) -> MetadataOutcome {
    readback.finish(
        reply,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &mut f.reads,
        &SummaryFields,
    )
}

fn confirmed(result: MetadataMutation) -> String {
    match result.next {
        MetadataNext::Finished(MetadataOutcome::Confirmed(MetadataUpdate(json))) => json,
        MetadataNext::Finished(outcome) => panic!("unexpected {outcome:?}"),
        MetadataNext::Readback(_) => panic!("the payload already confirms the change"),
    }
}

fn rejected(result: MetadataMutation) -> ViewerWriteRejection {
    match result.next {
        MetadataNext::Finished(MetadataOutcome::Rejected(error)) => error,
        _ => panic!("expected a definite rejection"),
    }
}

/// The pull request node of a read, as a mutation payload returns it.
fn pull_request(envelope: &str) -> &str {
    let name = r#""pullRequest": "#;
    let start = envelope.find(name).unwrap() + name.len();
    envelope.trim_end()[start..].strip_suffix("}}\n}").unwrap()
}

fn action(content: &str) -> String {
    format!(r#"{{"data":{{"action":{content}}}}}"#)
}
