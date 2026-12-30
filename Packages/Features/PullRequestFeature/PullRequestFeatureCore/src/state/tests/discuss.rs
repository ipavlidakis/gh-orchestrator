use super::*;
use crate::review::{Attempt, Phase, Target};

fn writing(body: &str) -> State {
    let mut state = open("");
    next_batch(&mut state);
    state.drain();
    state.active.clear();
    state.open_comment();
    state.writes.edit_body(body.into());
    state
}

fn submit(state: &mut State) -> Attempt {
    state.submit_review_draft().expect("one change")
}

#[test]
fn one_submit_sends_one_new_comment_on_the_pull_request() {
    let mut state = writing("Looks good");
    let attempt = submit(&mut state);
    let (tag, fields, expected) = attempt.operation();
    assert_eq!((tag, expected), ("addComment", "comment"));
    assert_eq!(fields["body"], "Looks good");
    assert_eq!(
        fields["pullRequestID"],
        state.summary.as_ref().unwrap().id.clone().unwrap()
    );
    assert!(state.submit_review_draft().is_none());
    assert!(!state.can_submit_review_draft());

    let outcome = attempt
        .outcome(json!({"id":"new","body":"Looks good","createdAt":1.0,"url":PR}))
        .unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.writes.body(&Target::Comment), "");
    assert_eq!(state.writes.composer, None);
    assert!(!state.writes.unsent());
    // The Conversation reads its rows again, without a refresh by the person.
    find(&mut state, &Resource::Activity);
}

#[test]
fn a_failure_and_an_uncertain_answer_keep_the_text() {
    let mut state = writing("Keep me");
    let attempt = submit(&mut state);
    state.writes.reject(attempt.id, "Not allowed.".into());
    assert_eq!(state.writes.body(&Target::Comment), "Keep me");
    assert!(state.writes.failed && state.writes.unsent());

    let attempt = submit(&mut state);
    state.writes.uncertain(attempt.id);
    state.writes.dismiss();
    state.open_comment();
    assert_eq!(state.writes.body(&Target::Comment), "Keep me");
    // The text cannot change or go out again until a read settles it.
    state.writes.edit_body("Other".into());
    assert_eq!(state.writes.body(&Target::Comment), "Keep me");
    assert!(state.submit_review_draft().is_none());
    let (tag, fields, _) = attempt.confirmation().unwrap();
    assert_eq!(tag, "confirmComment");
    assert!(fields["threadID"].is_null());
    assert_eq!(state.writes.check().unwrap().id, attempt.id);
    assert_eq!(state.writes.phase(), Some(Phase::Checking));
}

#[test]
fn a_comment_that_is_not_possible_says_why() {
    let mut state = writing("Text");
    assert_eq!(state.comment_block(), None);
    let summary = state.summary.as_mut().unwrap();
    summary.locked = Some(true);
    summary.repository = serde_json::from_value(json!({"viewerPermission":"READ"})).unwrap();
    assert!(state.comment_block().unwrap().contains("locked"));
    assert!(!state.can_submit_review_draft());
    assert!(state.submit_review_draft().is_none());

    state.summary.as_mut().unwrap().locked = Some(false);
    state.summary.as_mut().unwrap().is_archived = Some(true);
    assert!(state.comment_block().unwrap().contains("archived"));

    state.summary.as_mut().unwrap().is_archived = Some(false);
    state.errors.insert(Resource::Summary, "offline".into());
    assert!(
        state
            .comment_block()
            .unwrap()
            .contains("could not be reached")
    );
    assert_eq!(crate::sheet::sheet(&state)["canSubmit"], false);
}

#[test]
fn only_written_text_counts_as_a_draft() {
    let mut state = writing("  \n");
    assert!(!state.writes.unsent());
    state.writes.edit_body("a".into());
    state.writes.dismiss();
    assert!(state.writes.unsent());
}
