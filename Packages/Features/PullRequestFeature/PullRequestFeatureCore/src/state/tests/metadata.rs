use super::*;
use crate::{
    activity_filter::ActivityFilter,
    document,
    review::{Field, Phase},
    reviewers::ReviewStatus,
};

fn loaded() -> State {
    let mut state = open("");
    for _ in 0..3 {
        next_batch(&mut state);
    }
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_can_update = Some(true);
    summary.repository = Some(ReviewRepository {
        viewer_permission: Some("TRIAGE".into()),
    });
    state
}

fn rows(state: &State) -> Value {
    document::conversation(state, false, |_| String::new())
}

fn search(state: &mut State, query: &str) {
    let read = find(state, &Resource::Reviewers(query.into()));
    let value = response(&read);
    state.complete(read, Ok(value));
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
        state.summary.as_mut().unwrap().repository = Some(ReviewRepository {
            viewer_permission: Some(value.into()),
        });
    };
    assert!(state.can_edit(Field::Title) && state.can_edit(Field::Reviewers));
    // An outside author can rename the pull request but cannot request reviewers.
    permission(&mut state, "READ");
    assert!(state.can_edit(Field::Title) && !state.can_edit(Field::Reviewers));
    assert!(!state.open_picker(Field::Reviewers));
    permission(&mut state, "WRITE");
    state.summary.as_mut().unwrap().state = "MERGED".into();
    assert!(state.can_edit(Field::Title) && !state.can_edit(Field::Reviewers));
    state.summary.as_mut().unwrap().viewer_can_update = Some(false);
    assert!(!state.can_edit(Field::Title));
    assert!(state.edit_title("New", "Old").is_none());
    assert_eq!(rows(&state)["rows"][0]["canEditTitle"], false);
}

#[test]
fn the_picker_sends_only_new_choices_and_keeps_them_after_a_failure() {
    let mut state = loaded();
    let author = state.summary.as_ref().unwrap().author.clone().unwrap();
    assert!(state.open_picker(Field::Reviewers));
    search(&mut state, "");
    let picker = state.picker.as_ref().unwrap();
    assert!(picker.rows().iter().all(|row| row.title != author.login));
    assert!(state.submit_picker().is_none(), "nothing changed yet");

    choose(&mut state, "fixture-docs");
    choose(&mut state, "fixture-designer");
    choose(&mut state, "fixture-designer");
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
    assert_eq!(state.edit_phase(Field::Reviewers), Some(Phase::Sending));
    assert!(!state.open_picker(Field::Reviewers) && state.submit_picker().is_none());
    state.writes.reject(attempt.id, "GitHub denied it.".into());
    assert_eq!(
        state.writes.message.as_deref(),
        Some("Couldn’t request reviewers. GitHub denied it.")
    );
    assert!(state.open_picker(Field::Reviewers));
    assert_eq!(state.picker.as_ref().unwrap().difference(), difference);
}

#[test]
fn a_lost_reviewer_response_stays_uncertain_until_a_read_settles_it() {
    let mut state = loaded();
    state.open_picker(Field::Reviewers);
    search(&mut state, "");
    choose(&mut state, "fixture-docs");
    let attempt = state.submit_picker().unwrap();
    state.writes.uncertain(attempt.id);
    assert_eq!(state.edit_phase(Field::Reviewers), Some(Phase::Uncertain));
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
            .any(|row| row.is_team && row.name == "Team")
    );
    assert!(!found.iter().any(|row| row.0 == author.login));
}
