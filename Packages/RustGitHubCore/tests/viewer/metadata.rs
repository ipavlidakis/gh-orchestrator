use super::*;

const NO_SCOPE: &str = r#"{"errors":[{"type":"INSUFFICIENT_SCOPES","locations":[{"line":1,"column":1}],"message":"Your token has not been granted the required scopes."}]}"#;
const PAGE: &str = r#""pageInfo":{"hasNextPage":true,"endCursor":"next"}"#;

fn read(f: &mut Fixture, selection: ViewerConversationRead<'_>, operation: &str, fixture: &str) {
    subscribe(f, selection);
    let path = format!(
        "{}/tests/fixtures/viewer/{fixture}.request.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let wire = f.wire.0.borrow();
    let request = &wire.sent.last().unwrap().1;
    assert_post(request, operation, &std::fs::read(path).unwrap());
}

fn find(kind: ViewerSearch, after: Option<&str>) -> ViewerConversationRead<'_> {
    ViewerConversationRead::Search {
        kind,
        query: "de\"v",
        after,
    }
}

#[test]
fn summary_reads_metadata_and_survives_a_linked_issue_the_viewer_cannot_see() {
    let mut f = Fixture::new();
    subscribe(&mut f, ViewerConversationRead::Summary);
    let value = summary(last(&mut f, SUMMARY_RESPONSE).unwrap()).metadata;
    assert_eq!(value.viewer_can_assign, Some(true));
    assert_eq!(value.viewer_can_label, Some(true));
    let assignees = value.assignees.unwrap().nodes;
    assert_eq!(assignees[0].id, "U1");
    assert_eq!(assignees[1].actor.login, "review-bot");
    let label = &value.labels.unwrap().nodes[0];
    assert_eq!(
        (label.name.as_str(), label.color.as_str()),
        ("bug", "d73a4a")
    );
    let milestone = value.milestone.unwrap();
    assert_eq!((milestone.number, milestone.title.as_str()), (4, "Next"));
    assert_eq!(milestone.due_on, Fields.date("2026-10-10T00:00:00.500Z"));
    assert_eq!(value.closing_issues.unwrap().nodes[0].number, 12);
    assert_eq!(value.commit_count, Some(13));
    assert_eq!(value.ref_change_count, Some(2));
    assert_eq!(value.comment_count, Some(3));

    let denied = |path: &str| {
        String::from_utf8_lossy(SUMMARY_RESPONSE).replacen(
            '{',
            &format!(r#"{{"errors":[{{"type":"FORBIDDEN","message":"Denied","path":{path}}}],"#),
            1,
        )
    };
    subscribe(&mut f, ViewerConversationRead::Summary);
    let hidden = denied(r#"["repository","pullRequest","closingIssuesReferences","nodes",1]"#);
    assert!(last(&mut f, hidden).is_ok());
    subscribe(&mut f, ViewerConversationRead::Summary);
    let labels = denied(r#"["repository","pullRequest","labels"]"#);
    assert_eq!(
        last(&mut f, labels),
        Err(ViewerReadError::GraphQl(vec!["Denied".into()]))
    );
}

#[test]
fn each_search_keeps_its_own_cursor_and_decodes_its_own_candidates() {
    let mut f = Fixture::new();
    let label = r#"{"id":"L1","name":"bug","color":"d73a4a","description":null}"#;
    let milestone = r#"{"id":"M1","number":4,"title":"Next","url":"https://example.test/4","dueOn":null,"progressPercentage":92.5}"#;
    let project = r#"{"id":"P1","title":"Roadmap","url":"https://example.test/p","closed":false,"viewerCanUpdate":true}"#;
    let team = r#"{"id":"T1","name":"Core","slug":"core","avatarUrl":null,"url":null}"#;
    for (kind, operation, name, node, owned) in [
        (
            ViewerSearch::Labels,
            "findPullRequestLabels",
            "labels",
            label,
            false,
        ),
        (
            ViewerSearch::Milestones,
            "findPullRequestMilestones",
            "milestones",
            milestone,
            false,
        ),
        (
            ViewerSearch::RepositoryProjects,
            "findPullRequestProjects",
            "projectsV2",
            project,
            false,
        ),
        (
            ViewerSearch::OwnerProjects,
            "findPullRequestOwnerProjects",
            "projectsV2",
            project,
            true,
        ),
        (
            ViewerSearch::Teams,
            "findPullRequestTeams",
            "teams",
            team,
            true,
        ),
    ] {
        let fixture = operation
            .trim_start_matches("findPullRequest")
            .to_lowercase();
        read(
            &mut f,
            find(kind, None),
            operation,
            &format!("search-{fixture}"),
        );
        let content = format!(r#"{{"{name}":{{"nodes":[{node}],{PAGE}}}}}"#);
        let content = if owned {
            format!(r#"{{"owner":{content}}}"#)
        } else {
            content
        };
        let body = format!(r#"{{"data":{{"repository":{content}}}}}"#);
        match last(&mut f, &body).unwrap() {
            ViewerConversationResult::Labels(page) => assert_eq!(page.nodes[0].id, "L1"),
            ViewerConversationResult::Milestones(page) => assert_eq!(page.nodes[0].id, "M1"),
            ViewerConversationResult::Projects(page) => {
                assert!(page.nodes[0].viewer_can_update && page.nodes[0].status.is_none());
            }
            ViewerConversationResult::Teams(page) => assert_eq!(page.nodes[0].slug, "core"),
            other => panic!("unexpected page {other:?}"),
        }
    }
    // Another search in between does not retire the cursor.
    subscribe(&mut f, find(ViewerSearch::Labels, Some("next")));
    assert_eq!(
        f.viewer.subscribe_conversation(
            find(ViewerSearch::Labels, Some("other")),
            scope(&f.catalog),
            &f.endpoints,
            &mut f.reads
        ),
        Err(ViewerReadError::Viewer(ViewerError::InvalidCursor))
    );
}

#[test]
fn an_owner_without_teams_has_an_empty_page() {
    let mut f = Fixture::new();
    subscribe(&mut f, find(ViewerSearch::Teams, None));
    let ViewerConversationResult::Teams(page) =
        last(&mut f, r#"{"data":{"repository":{"owner":{}}}}"#).unwrap()
    else {
        panic!("expected teams")
    };
    assert!(page.nodes.is_empty() && !page.page_info.has_next_page);
}

#[test]
fn project_items_and_team_requests_decode_their_details() {
    let mut f = Fixture::new();
    read(
        &mut f,
        ViewerConversationRead::ProjectItems,
        "pullRequestProjectItems",
        "project-items",
    );
    let ViewerConversationResult::ProjectItems(items) = last(
        &mut f,
        include_bytes!("../fixtures/viewer/project-items.response.json"),
    )
    .unwrap() else {
        panic!("expected project items")
    };
    let item = &items.nodes[0];
    assert_eq!(item.status_option.as_deref(), Some("todo"));
    let status = item.project.status.as_ref().unwrap();
    assert_eq!(status.options[1].name, "Done");
    // Another field type can also be named Status.
    assert_eq!(items.nodes[1].project.status, None);
    assert_eq!(items.nodes[1].status_option, None);

    read(
        &mut f,
        ViewerConversationRead::ReviewRequests,
        "pullRequestReviewRequests",
        "review-requests",
    );
    let ViewerConversationResult::ReviewRequests(requests) = last(
        &mut f,
        include_bytes!("../fixtures/viewer/review-requests.response.json"),
    )
    .unwrap() else {
        panic!("expected review requests")
    };
    let team = &requests.review_requests.nodes[1];
    assert_eq!(team.as_code_owner, Some(true));
    assert_eq!(team.team.as_ref().unwrap().slug, "core");
}

#[test]
fn a_missing_scope_is_distinct_and_leaves_the_summary_readable() {
    let mut f = Fixture::new();
    for (selection, missing) in [
        (ViewerConversationRead::ProjectItems, ViewerScope::Project),
        (
            find(ViewerSearch::RepositoryProjects, None),
            ViewerScope::Project,
        ),
        (
            find(ViewerSearch::OwnerProjects, None),
            ViewerScope::Project,
        ),
        (find(ViewerSearch::Teams, None), ViewerScope::ReadOrg),
        (ViewerConversationRead::ReviewRequests, ViewerScope::ReadOrg),
    ] {
        subscribe(&mut f, selection);
        assert_eq!(
            last(&mut f, NO_SCOPE),
            Err(ViewerReadError::MissingScope(missing))
        );
    }
    subscribe(&mut f, ViewerConversationRead::Summary);
    let request = f
        .wire
        .0
        .borrow()
        .sent
        .last()
        .unwrap()
        .1
        .body
        .clone()
        .unwrap();
    let request = String::from_utf8(request).unwrap();
    assert!(!request.contains("project") || !request.contains("projectItems"));
    for name in ["on Organization", "on Team", "teams", "organization"] {
        assert!(!request.contains(name), "{name}");
    }
    assert!(last(&mut f, SUMMARY_RESPONSE).is_ok());

    // GitHub returns an empty object for an assigned organization.
    subscribe(&mut f, ViewerConversationRead::Summary);
    let bot = r#"{"id":"B1","login":"review-bot","avatarUrl":null,"url":"https://github.com/apps/review-bot"}"#;
    let body = String::from_utf8_lossy(SUMMARY_RESPONSE);
    assert!(body.contains(bot));
    let value = summary(last(&mut f, body.replace(bot, "{}")).unwrap());
    assert_eq!(value.metadata.assignees.unwrap().nodes.len(), 1);
}

#[test]
fn a_repeated_first_page_replaces_the_pending_read() {
    for selection in [
        ViewerConversationRead::Summary,
        ViewerConversationRead::ProjectItems,
        ViewerConversationRead::ReviewRequests,
        FIRST,
        ViewerConversationRead::Threads { after: None },
    ] {
        let mut f = Fixture::new();
        let old = subscribe(&mut f, selection);
        let new = subscribe(&mut f, selection);
        assert_ne!(old, new);
        assert_eq!(f.wire.0.borrow().sent.len(), 2, "{selection:?}");
        let first = f.wire.0.borrow().sent[0].0;
        assert_eq!(f.wire.0.borrow().cancelled, [first]);
        assert!(reply(&mut f, 0, 200, SUMMARY_RESPONSE).is_empty());
        let replies = reply(&mut f, 1, 200, SUMMARY_RESPONSE);
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].subscription, new);
    }
    // A later page does not replace a pending first page.
    let mut f = Fixture::new();
    subscribe(&mut f, FIRST);
    let next = ViewerConversationRead::Activity {
        after: Some("next"),
    };
    assert_eq!(
        f.viewer
            .subscribe_conversation(next, scope(&f.catalog), &f.endpoints, &mut f.reads),
        Err(ViewerReadError::Viewer(ViewerError::UnexpectedReply))
    );
}

#[test]
fn ref_changes_carry_both_ends() {
    let mut f = Fixture::new();
    subscribe(&mut f, FIRST);
    let at = r#""createdAt":"2026-10-10T00:00:01Z","actor":{"login":"octo"}"#;
    let nodes = [
        format!(
            r#"{{"__typename":"BaseRefChangedEvent","id":"E1",{at},"before":"main","after":"develop"}}"#
        ),
        format!(
            r#"{{"__typename":"AutomaticBaseChangeSucceededEvent","id":"E2",{at},"before":"stack-1","after":"main"}}"#
        ),
        format!(
            r#"{{"__typename":"HeadRefForcePushedEvent","id":"E3",{at},"beforeCommit":{{"oid":"aaa"}},"afterCommit":{{"oid":"bbb"}}}}"#
        ),
        format!(
            r#"{{"__typename":"BaseRefForcePushedEvent","id":"E4",{at},"beforeCommit":null,"afterCommit":{{"oid":"ccc"}}}}"#
        ),
    ];
    let body = envelope(&format!(
        r#"{{"timelineItems":{{"nodes":[{}],"pageInfo":{{"hasNextPage":false}}}}}}"#,
        nodes.join(",")
    ));
    let page = activity(last(&mut f, body).unwrap());
    let ends: Vec<_> = page
        .nodes
        .iter()
        .map(|node| (node.before.as_deref(), node.after.as_deref()))
        .collect();
    assert_eq!(
        ends,
        [
            (Some("main"), Some("develop")),
            (Some("stack-1"), Some("main")),
            (Some("aaa"), Some("bbb")),
            (None, Some("ccc")),
        ]
    );
    assert_eq!(page.nodes[2].author.as_ref().unwrap().login, "octo");
}
