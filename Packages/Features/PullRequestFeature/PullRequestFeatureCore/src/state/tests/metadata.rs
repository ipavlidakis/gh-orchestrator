use super::*;
use crate::wire::metadata::MissingScope;
use crate::{
    activity_filter::ActivityFilter,
    document, fixture,
    review::{Attempt, Field, Phase},
    reviewers::ReviewStatus,
};

mod recovery;

fn repository(permission: Option<String>) -> Option<ReviewRepository> {
    serde_json::from_value(json!({"viewerPermission":permission})).ok()
}

fn loaded() -> State {
    let mut state = open("");
    for _ in 0..3 {
        next_batch(&mut state);
    }
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_can_update = Some(true);
    summary.repository = repository(Some("TRIAGE".into()));
    state
}

fn rows(state: &State) -> Value {
    document::conversation(state, false, |_| String::new())
}

fn search(state: &mut State, query: &str) {
    let reads = state.drain();
    assert!(!reads.is_empty());
    for read in reads {
        assert!(matches!(&read.resource, Resource::Choices(_, text) if text == query));
        let value = response(&read);
        state.complete(read, Ok(value));
    }
}

fn choose(state: &mut State, login: &str) {
    let picker = state.picker.as_mut().unwrap();
    let index = picker
        .rows()
        .iter()
        .position(|row| row.title == login)
        .unwrap();
    picker.toggle(index);
}

#[test]
fn a_filter_hides_other_rows_until_a_jump_needs_one_of_them() {
    let mut state = loaded();
    let mut commit = state.activity.rows[0].clone();
    commit.id = "commit-1".into();
    commit.kind = "PullRequestCommit".into();
    let mut push = commit.clone();
    push.id = "push-1".into();
    push.kind = "HeadRefForcePushedEvent".into();
    state.activity.rows.extend([commit, push]);
    assert!(state.hidden_activity().is_empty());

    state.set_activity_filter(Some(ActivityFilter::Commits));
    let hidden = state.hidden_activity();
    assert!(!hidden.contains(&"commit-1") && hidden.contains(&"push-1"));
    assert!(hidden.contains(&"thread-root"));
    assert_eq!(rows(&state)["filter"], "Commits");

    state.set_activity_filter(Some(ActivityFilter::BranchChanges));
    assert!(!state.hidden_activity().contains(&"push-1"));
    assert_eq!(state.activity_count(ActivityFilter::BranchChanges), 1);
    // GitHub's total counts the pages that this window did not load.
    state.summary.as_mut().unwrap().timeline_ref_changes =
        serde_json::from_value(json!({"filteredCount":7})).unwrap();
    assert_eq!(state.activity_count(ActivityFilter::BranchChanges), 7);

    // A comment that the filter shows keeps it. A hidden one clears it.
    state.set_activity_filter(Some(ActivityFilter::Comments));
    state.focus_comment("thread-root".into());
    assert_eq!(state.activity_filter, Some(ActivityFilter::Comments));
    state.focus_comment("commit-1".into());
    assert_eq!(state.activity_filter, None);
}

#[test]
fn edit_controls_need_the_rights_for_their_field() {
    let mut state = loaded();
    let permission = |state: &mut State, value: &str| {
        state.summary.as_mut().unwrap().repository = repository(Some(value.into()));
    };
    assert!(state.can_edit(Field::Title) && state.can_edit(Field::Reviewers));
    // An outside author can rename the pull request but cannot request reviewers.
    permission(&mut state, "READ");
    assert!(state.can_edit(Field::Title) && !state.can_edit(Field::Reviewers));
    assert!(!state.open_picker(Field::Reviewers, None));
    permission(&mut state, "WRITE");
    state.summary.as_mut().unwrap().state = "MERGED".into();
    assert!(state.can_edit(Field::Title) && !state.can_edit(Field::Reviewers));
    state.summary.as_mut().unwrap().viewer_can_update = Some(false);
    assert!(!state.can_edit(Field::Title));
    assert!(state.edit_title("New", "Old").is_none());
    assert_eq!(rows(&state)["rows"][0]["canEditTitle"], false);
}

fn without_teams(state: &mut State) {
    let read = MissingScope::ReadOrg;
    state.review_requests = None;
    state
        .errors
        .insert(Resource::ReviewRequests, read.message().into());
}

#[test]
fn without_team_access_the_picker_only_adds_people_and_keeps_them_after_a_failure() {
    let mut state = loaded();
    without_teams(&mut state);
    state.summary.as_mut().unwrap().review_requests = serde_json::from_value(json!({"pageInfo":
        {"hasNextPage":false}, "nodes":[{"id":"request-1","requestedReviewer":
        {"__typename":"User","id":"U_fixture-triager","login":"fixture-triager"}}]}))
    .unwrap();
    submits_only_new(state);
}

fn submits_only_new(mut state: State) {
    let author = state.summary.as_ref().unwrap().author.clone().unwrap();
    assert!(state.open_picker(Field::Reviewers, None));
    search(&mut state, "");
    let picker = state.picker.as_ref().unwrap();
    assert!(picker.rows().iter().all(|row| row.title != author.login));
    assert!(state.submit_picker().is_none(), "nothing changed yet");

    choose(&mut state, "fixture-docs");
    choose(&mut state, "fixture-designer");
    choose(&mut state, "fixture-designer");
    choose(&mut state, "fixture-triager");
    // A selected person stays selected when the search no longer finds them.
    state.search_picker("robin".into());
    search(&mut state, "robin");
    choose(&mut state, "fixture-reviewer");
    let difference = state.picker.as_ref().unwrap().difference();
    assert_eq!(difference.added, ["U_fixture-docs", "U_fixture-reviewer"]);
    assert!(difference.removed.is_empty());

    let attempt = state.submit_picker().unwrap();
    assert_eq!(
        attempt.operation(),
        (
            "requestReviewers",
            json!({"userIDs":["U_fixture-docs", "U_fixture-reviewer"]}),
            "reviewers"
        )
    );
    assert_eq!(
        state.edit_phase(Field::Reviewers, None),
        Some(Phase::Sending)
    );
    assert!(!state.open_picker(Field::Reviewers, None) && state.submit_picker().is_none());
    state.writes.reject(attempt.id, "GitHub denied it.".into());
    assert_eq!(
        state.writes.message.as_deref(),
        Some("Couldn’t change the reviewers. GitHub denied it.")
    );
    assert!(state.open_picker(Field::Reviewers, None));
    assert_eq!(state.picker.as_ref().unwrap().difference(), difference);
}

#[test]
fn a_lost_reviewer_response_stays_uncertain_until_a_read_settles_it() {
    let mut state = loaded();
    without_teams(&mut state);
    state.open_picker(Field::Reviewers, None);
    search(&mut state, "");
    choose(&mut state, "fixture-docs");
    let attempt = state.submit_picker().unwrap();
    state.writes.uncertain(attempt.id);
    assert_eq!(
        state.edit_phase(Field::Reviewers, None),
        Some(Phase::Uncertain)
    );
    assert!(state.submit_picker().is_none(), "never sent twice");
    assert_eq!(attempt.confirmation().unwrap().0, "summary");

    let summary = |login: &str| {
        json!({"id":"PR_viewer_fixture", "reviewRequests":{"pageInfo":{"hasNextPage":false}, "nodes":[
            {"id":"request-1", "requestedReviewer":{"__typename":"User","id":format!("U_{login}"),"login":login}}]}})
    };
    assert!(attempt.left_unchanged(&summary("fixture-designer")));
    assert!(attempt.outcome(summary("fixture-designer")).is_none());
    assert!(!attempt.left_unchanged(&summary("fixture-docs")));
    let outcome = attempt.outcome(summary("fixture-docs")).unwrap();
    assert!(outcome.changes_dashboard());
    state.writes.check();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.writes.phase(), None);
    assert!(state.picker.is_none());
    let reviewers = state.reviewers();
    let docs = reviewers.iter().find(|row| row.name == "fixture-docs");
    assert_eq!(docs.unwrap().status, ReviewStatus::Pending);
}

#[test]
fn a_title_edit_uses_the_title_that_the_viewer_saw() {
    let mut state = loaded();
    let old = state.summary.as_ref().unwrap().title.clone();
    assert!(state.edit_title(" ", &old).is_none());
    assert!(state.edit_title(&format!(" {old} "), &old).is_none());
    let attempt = state.edit_title(" Renamed ", &old).unwrap();
    let (tag, fields, _) = attempt.operation();
    assert_eq!((tag, &fields["title"]), ("updateText", &json!("Renamed")));
    assert_eq!(fields["expectedTitle"], old);
    assert_eq!(rows(&state)["rows"][0]["titlePhase"], "sending");
    let receipt = |title: &str| json!({"id":"PR_viewer_fixture","title":title,"body":"Body","bodyHTML":"<p>Body</p>"});
    assert!(attempt.left_unchanged(&receipt(&old)));
    assert!(attempt.outcome(receipt("Other")).is_none());
    let outcome = attempt.outcome(receipt("Renamed")).unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.summary.as_ref().unwrap().title, "Renamed");
    assert_eq!(rows(&state)["rows"][0]["titlePhase"], Value::Null);
}

#[test]
fn reviewers_keep_a_decision_after_a_comment_and_drop_it_after_a_new_request() {
    let mut state = loaded();
    let template = state.activity.rows[0].clone();
    let review = |id: &str, login: &str, verdict: &str| {
        let mut row = template.clone();
        row.id = id.into();
        row.kind = "PullRequestReview".into();
        row.state = Some(verdict.into());
        row.author = serde_json::from_value(json!({"login":login})).unwrap();
        row
    };
    let author = state.summary.as_ref().unwrap().author.clone().unwrap();
    state.activity.rows = vec![
        review("1", "fixture-a", "APPROVED"),
        review("2", "Fixture-A", "COMMENTED"),
        review("3", "fixture-pending", "CHANGES_REQUESTED"),
        review("4", &author.login, "COMMENTED"),
    ];
    let reviewers = state.reviewers();
    let found: Vec<_> = reviewers
        .iter()
        .map(|row| (row.name.as_str(), row.status, row.review.as_deref()))
        .collect();
    assert_eq!(found[0], ("fixture-a", ReviewStatus::Approved, Some("1")));
    assert!(found.contains(&("fixture-pending", ReviewStatus::Pending, None)));
    assert!(
        reviewers
            .iter()
            .any(|row| row.is_team && row.name == "Platform")
    );
    assert!(!found.iter().any(|row| row.0 == author.login));
}

fn submit(state: &mut State) -> (Attempt, &'static str, Value) {
    let attempt = state.submit_picker().unwrap();
    let (tag, fields, _) = attempt.operation();
    (attempt, tag, fields)
}

fn list(nodes: &[Value]) -> Value {
    json!({"nodes":nodes, "pageInfo":{"hasNextPage":false}})
}

/// A pull request whose assignees, labels and milestone the viewer can change.
fn editable() -> State {
    let mut state = loaded();
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_can_assign = Some(true);
    summary.viewer_can_label = Some(true);
    summary.assignees = serde_json::from_value(list(&fixture::assignees())).unwrap();
    summary.labels = serde_json::from_value(list(&fixture::labels()[..2])).unwrap();
    summary.milestone = serde_json::from_value(fixture::milestones()[0].clone()).unwrap();
    state
}

#[test]
fn with_team_access_one_write_adds_and_removes_people_and_teams() {
    let mut state = loaded();
    assert!(state.open_picker(Field::Reviewers, None));
    search(&mut state, "");
    choose(&mut state, "fixture-pending");
    choose(&mut state, "Platform");
    choose(&mut state, "Documentation");
    choose(&mut state, "fixture-docs");
    let (attempt, tag, fields) = submit(&mut state);
    assert_eq!(tag, "updateReviewers");
    assert_eq!(
        fields,
        json!({"addUserIDs":["U_fixture-docs"],"addTeamIDs":["T_docs"],
            "removeIDs":["T_platform","U_fixture-pending"]})
    );
    // The confirming read keeps team details, which the summary does not have.
    assert_eq!(attempt.confirmation().unwrap().0, "reviewRequests");
    let reply = |ids: &[&str]| {
        let nodes: Vec<_> = ids
            .iter()
            .map(|id| json!({"id":id,"requestedReviewer":{"__typename":"User","id":id,"login":id}}))
            .collect();
        json!({"id":"PR_viewer_fixture","reviewRequests":list(&nodes)})
    };
    let partial = reply(&["U_fixture-docs", "T_docs", "T_platform"]);
    assert!(attempt.outcome(partial.clone()).is_none() && attempt.left_unchanged(&partial));
    let outcome = attempt
        .outcome(reply(&["U_fixture-docs", "T_docs"]))
        .unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.current_requests().unwrap().nodes.len(), 2);
}

#[test]
fn a_new_set_sends_the_values_that_the_viewer_saw() {
    let mut state = editable();
    state.open_picker(Field::Labels, None);
    search(&mut state, "");
    choose(&mut state, "performance");
    choose(&mut state, "bug");
    let (attempt, tag, fields) = submit(&mut state);
    assert_eq!(tag, "setLabels");
    assert_eq!(
        fields,
        json!({"ids":["L_bug","L_offline"],"expected":["L_offline","L_performance"]})
    );
    // Someone else added a label. The unsent change applies to the new set.
    state.writes.reject(attempt.id, "stale".into());
    let current = [0, 1, 3].map(|index| fixture::labels()[index].clone());
    state.summary.as_mut().unwrap().labels = serde_json::from_value(list(&current)).unwrap();
    state.open_picker(Field::Labels, None);
    let (attempt, _, fields) = submit(&mut state);
    assert_eq!(
        fields["ids"],
        json!(["L_bug", "L_documentation", "L_offline"])
    );
    assert_eq!(
        fields["expected"],
        json!(["L_documentation", "L_offline", "L_performance"])
    );
    let saved = [2, 3, 0].map(|index| fixture::labels()[index].clone());
    let receipt = json!({"id":"PR_viewer_fixture","assignees":list(&[]),"labels":list(&saved)});
    let outcome = attempt.outcome(receipt).unwrap();
    state.apply_review_receipt(&attempt, outcome);
    let summary = state.summary.as_ref().unwrap();
    assert_eq!(summary.labels.as_ref().unwrap().nodes.len(), 3);
    assert!(summary.milestone.is_none() && state.picker.is_none());
}

#[test]
fn the_milestone_picker_keeps_one_choice_and_can_clear_it() {
    let mut state = editable();
    state.open_picker(Field::Milestone, None);
    search(&mut state, "");
    choose(&mut state, "Reconnect");
    assert_eq!(state.picker.as_ref().unwrap().difference().removed, ["M_0"]);
    let (attempt, tag, fields) = submit(&mut state);
    assert_eq!(
        (tag, &fields),
        ("setMilestone", &json!({"id":"M_1","expected":"M_0"}))
    );
    state.writes.reject(attempt.id, "denied".into());
    state.open_picker(Field::Milestone, None);
    choose(&mut state, "Reconnect");
    let (attempt, _, fields) = submit(&mut state);
    assert_eq!(fields, json!({"id":null,"expected":"M_0"}));
    let cleared = json!({"id":"PR_viewer_fixture","assignees":list(&[]),"labels":list(&[])});
    assert!(attempt.outcome(cleared).is_some());
}

#[test]
fn projects_are_sent_one_at_a_time_and_stop_after_a_failure() {
    let mut state = editable();
    assert!(state.open_picker(Field::Projects, None));
    search(&mut state, "");
    for title in ["Roadmap", "Release 2.0", "Quality"] {
        choose(&mut state, title);
    }
    let (attempt, tag, fields) = submit(&mut state);
    assert_eq!(tag, "removeProjectItem");
    assert_eq!(
        fields,
        json!({"projectID":"P_roadmap","itemID":"I_roadmap"})
    );
    assert!(
        state
            .edit_phase(Field::Projects, Some("I_roadmap"))
            .is_some()
    );
    let outcome = attempt.outcome(json!({"projectID":"P_roadmap"})).unwrap();
    assert!(!outcome.changes_dashboard());
    state.apply_review_receipt(&attempt, outcome);
    assert!(state.project_items.as_ref().unwrap().nodes.is_empty());

    let next = state.continue_picker(&attempt).unwrap();
    assert_eq!(next.operation().1, json!({"projectID":"P_quality"}));
    // The confirming read lists every project of the pull request.
    let empty = list(&[]);
    assert!(next.left_unchanged(&empty) && next.outcome(empty).is_none());
    let more = json!({"nodes":[], "pageInfo":{"hasNextPage":true,"endCursor":"2"}});
    assert!(
        !next.left_unchanged(&more),
        "the item can be on the next page"
    );
    let found = list(&[fixture::project_item("quality", None)]);
    let outcome = next.outcome(found).unwrap();
    state.apply_review_receipt(&next, outcome);
    let last = state.continue_picker(&next).unwrap();
    state.writes.reject(last.id, "denied".into());
    assert!(state.continue_picker(&last).is_none());
    assert_eq!(state.project_items.as_ref().unwrap().nodes.len(), 1);
}

#[test]
fn a_status_change_needs_a_writable_project_item() {
    let mut state = editable();
    assert!(state.open_picker(Field::Status, Some("I_roadmap")));
    assert!(state.drain().is_empty(), "the options are already here");
    choose(&mut state, "Done");
    let (attempt, tag, fields) = submit(&mut state);
    assert_eq!(tag, "setProjectStatus");
    assert_eq!(
        fields,
        json!({"projectID":"P_roadmap","itemID":"I_roadmap","optionID":"done","expected":"progress"})
    );
    let item = fixture::project_item("roadmap", Some("done"));
    let outcome = attempt
        .outcome(json!({"projectID":"P_roadmap","item":item}))
        .unwrap();
    state.apply_review_receipt(&attempt, outcome);
    let item = state.project_item("I_roadmap").unwrap();
    assert_eq!(item.status_option(), Some("done"));
    assert!(state.picker.is_none());

    let mut archived = fixture::project_item("roadmap", None);
    archived["isArchived"] = true.into();
    state.project_items = serde_json::from_value(list(&[archived])).unwrap();
    assert!(!state.open_picker(Field::Status, Some("I_roadmap")));
}

#[test]
fn a_missing_project_scope_stays_in_its_section() {
    let mut state = open("");
    let reads = state.drain();
    for read in reads {
        let result = if read.resource == Resource::ProjectItems {
            Err(BackendFailure::Request {
                status: None,
                message: MissingScope::Project.message().into(),
            })
        } else {
            Ok(response(&read))
        };
        state.complete(read, result);
    }
    let error = state.errors.get(&Resource::ProjectItems).unwrap();
    assert!(error.contains("gh auth refresh -s project"));
    state.summary.as_mut().unwrap().repository = repository(Some("ADMIN".into()));
    assert!(!state.can_edit(Field::Projects));
    assert!(state.can_edit(Field::Reviewers) && state.can_edit(Field::Milestone));
}

#[test]
fn a_set_that_is_not_complete_is_read_only() {
    let mut state = editable();
    assert!(state.can_edit(Field::Assignees) && state.can_edit(Field::Labels));
    let summary = state.summary.as_mut().unwrap();
    summary.labels.as_mut().unwrap().page_info.has_next_page = true;
    summary.viewer_can_assign = Some(false);
    assert!(!state.can_edit(Field::Assignees) && !state.can_edit(Field::Labels));
}

#[test]
fn ref_changes_name_their_branches_and_commits() {
    let mut state = loaded();
    let mut change = state.activity.rows[0].clone();
    change.kind = "BaseRefChangedEvent".into();
    change.before = Some("develop".into());
    change.after = Some("main".into());
    let mut push = change.clone();
    push.id = "push".into();
    push.kind = "HeadRefForcePushedEvent".into();
    push.before = None;
    push.after = Some("4f2c9d7be1a3".into());
    state.activity.rows = vec![change, push];
    state.threads.rows.clear();
    let document = rows(&state);
    let text = |index: usize| document["rows"][index]["subtitle"].clone();
    assert_eq!(text(1), "force-pushed the head branch to 4f2c9d7");
    assert_eq!(text(2), "changed the base branch from develop to main");
}
