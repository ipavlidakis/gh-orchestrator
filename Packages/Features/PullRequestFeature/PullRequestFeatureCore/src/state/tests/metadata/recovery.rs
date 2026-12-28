//! Replaced teams, lost team access, repeated edits and archived repositories.
use super::*;

#[test]
fn a_team_that_github_replaced_confirms_a_reply_but_not_a_later_read() {
    let mut state = loaded();
    state.open_picker(Field::Reviewers, None);
    search(&mut state, "");
    choose(&mut state, "Documentation");
    let (attempt, _, fields) = submit(&mut state);
    assert_eq!(fields["addTeamIDs"], json!(["T_docs"]));
    // Code review assignment put a member in the place of the team.
    let reply = |id: &str, kind: &str| {
        json!({"id":"PR_viewer_fixture","reviewRequests":list(&[json!({"id":"R1",
            "requestedReviewer":{"__typename":kind,"id":id,"login":id,"name":id}})])})
    };
    let replaced = reply("U_member", "User");
    assert!(attempt.observed(replaced.clone()).is_none());
    assert!(
        !attempt.left_unchanged(&replaced),
        "a retry could add more people"
    );
    assert!(attempt.observed(reply("T_docs", "Team")).is_some());
    let outcome = attempt.outcome(replaced).unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.writes.phase(), None);
    assert_eq!(state.current_requests().unwrap().nodes.len(), 1);
}

#[test]
fn a_change_that_needs_team_access_waits_for_it_in_the_open_picker() {
    for name in ["Platform", "Documentation"] {
        let mut state = loaded();
        state.open_picker(Field::Reviewers, None);
        search(&mut state, "");
        choose(&mut state, "fixture-docs");
        choose(&mut state, name);
        let changes = state.picker.as_ref().unwrap().difference();
        let failure = MissingScope::ReadOrg.message();
        state
            .errors
            .insert(Resource::ReviewRequests, failure.into());
        assert!(state.needs_team_access() && state.submit_picker().is_none());
        assert_eq!(state.writes.phase(), None);
        let picker = state.picker.as_ref().unwrap();
        assert!(picker.open && picker.difference() == changes);

        // Another attempt reads the teams again and then sends the same choices.
        state.load_choices();
        next_batch(&mut state);
        assert!(!state.needs_team_access());
        let (_, tag, fields) = submit(&mut state);
        assert_eq!(tag, "updateReviewers");
        assert_eq!(fields["addUserIDs"], json!(["U_fixture-docs"]));
    }
}

#[test]
fn an_edit_after_an_edit_keeps_the_newer_value_and_no_error() {
    let mut state = loaded();
    let rename = |state: &mut State, title: &str| {
        let old = state.summary.as_ref().unwrap().title.clone();
        let attempt = state.edit_title(title, &old).unwrap();
        let receipt = json!({"id":"PR_viewer_fixture","title":title,"body":"Body"});
        let outcome = attempt.outcome(receipt).unwrap();
        state.apply_review_receipt(&attempt, outcome);
        find(state, &Resource::Summary)
    };
    let first = rename(&mut state, "First");
    let second = rename(&mut state, "Second");
    let stale = response(&first);
    // The runtime cancels the first read. Its reply cannot change the window.
    state.complete(first.clone(), Err(BackendFailure::Cancelled));
    state.complete(first, Ok(stale));
    assert_eq!(state.summary.as_ref().unwrap().title, "Second");
    assert!(state.errors.is_empty() && state.loading(&Resource::Summary));
    let mut current = response(&second);
    current["title"] = "Second".into();
    state.complete(second, Ok(current));
    assert_eq!(state.summary.as_ref().unwrap().title, "Second");
    assert!(state.errors.is_empty() && !state.loading(&Resource::Summary));
}

#[test]
fn an_archived_repository_has_no_edit_controls() {
    let mut state = editable();
    let fields = [
        Field::Reviewers,
        Field::Assignees,
        Field::Labels,
        Field::Projects,
        Field::Milestone,
    ];
    assert!(fields.iter().all(|field| state.can_edit(*field)));
    assert!(!state.lifecycle_changes().is_empty());
    let summary = state.summary.as_mut().unwrap();
    assert_eq!(summary.is_archived, Some(false));
    summary.repository =
        serde_json::from_value(json!({"viewerPermission":"ADMIN","isArchived":true})).unwrap();
    assert!(fields.iter().all(|field| !state.can_edit(*field)));
    assert!(state.lifecycle_changes().is_empty() && !state.can_write());
}
