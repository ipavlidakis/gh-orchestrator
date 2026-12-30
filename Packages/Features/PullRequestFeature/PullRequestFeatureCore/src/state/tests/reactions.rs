use super::*;
use crate::review::Attempt;

fn loaded() -> State {
    let mut state = open("");
    next_batch(&mut state);
    state.drain();
    state.active.clear();
    let row = &mut state.activity.rows[0];
    row.viewer_can_react = Some(true);
    row.reaction_groups = Some(json!([
        {"content":"HEART","viewerHasReacted":true,"reactors":{"totalCount":2}}
    ]));
    state
}

fn answer(attempt: &Attempt, id: &str, reacted: bool) -> serde_json::Value {
    assert_eq!(attempt.operation().0, "setReaction");
    json!({"id":id,"viewerCanReact":true,"reactionGroups":
        [{"content":"HEART","viewerHasReacted":reacted,"reactors":{"totalCount":1}}]})
}

#[test]
fn a_click_removes_the_reaction_the_person_has_and_adds_one_they_lack() {
    let mut state = loaded();
    let id = state.activity.rows[0].id.clone();
    let attempt = state.react(&id, "HEART").unwrap();
    assert_eq!(attempt.operation().1["added"], false);
    assert!(state.react(&id, "EYES").is_none(), "one change at a time");
    // An answer that still has the reaction confirms nothing.
    assert!(attempt.outcome(answer(&attempt, &id, true)).is_none());
    let outcome = attempt.outcome(answer(&attempt, &id, false)).unwrap();
    state.apply_review_receipt(&attempt, outcome);
    assert_eq!(state.writes.phase(), None);
    let groups = state.activity.rows[0].reaction_groups.as_ref().unwrap();
    assert_eq!(groups[0]["reactors"]["totalCount"], 1);
    assert_eq!(
        state.react(&id, "EYES").unwrap().operation().1["added"],
        true
    );
}

#[test]
fn an_unconfirmed_reaction_holds_nothing_back() {
    let mut state = loaded();
    let id = state.activity.rows[0].id.clone();
    let attempt = state.react(&id, "HEART").unwrap();
    state.writes.uncertain(attempt.id);
    assert_eq!(state.writes.phase(), None);
    assert!(state.writes.failed);
}

#[test]
fn no_change_without_permission_or_for_an_unknown_reaction() {
    let mut state = loaded();
    let id = state.activity.rows[0].id.clone();
    assert!(state.react(&id, "PARTY").is_none());
    assert!(state.react("elsewhere", "HEART").is_none());
    state.activity.rows[0].viewer_can_react = Some(false);
    assert!(state.react(&id, "HEART").is_none());
}

#[test]
fn a_reply_read_on_its_way_cannot_bring_the_old_counts_back() {
    let mut state = loaded();
    // A comment that came with its thread, without a list of replies.
    let id = "thread-only".to_owned();
    let thread = state.threads.rows[0].id.clone();
    state.replies.entry(thread).or_default().rows.clear();
    let comment = &mut state.threads.rows[0].comments.nodes[0];
    comment.id = id.clone();
    comment.viewer_can_react = Some(true);
    comment.reaction_groups = Some(json!([]));
    let read = Resource::Replies(state.threads.rows[0].id.clone());
    state.enqueue(read.clone(), None, None, 0);
    assert!(state.loading(&read));
    let ticket = state.active[&read];

    let attempt = state.react(&id, "HEART").unwrap();
    let outcome = attempt.outcome(answer(&attempt, &id, true)).unwrap();
    state.apply_review_receipt(&attempt, outcome);

    // The reply list is read again, with a new ticket.
    assert_ne!(state.active[&read], ticket);
}

#[test]
fn a_refresh_that_a_reaction_interrupts_starts_again() {
    let mut state = loaded();
    let id = state.activity.rows[0].id.clone();
    state.refresh_window();
    state.drain();
    assert!(state.loading(&Resource::Activity) && state.loading(&Resource::Threads));

    let attempt = state.react(&id, "HEART").unwrap();
    let outcome = attempt.outcome(answer(&attempt, &id, false)).unwrap();
    state.apply_review_receipt(&attempt, outcome);

    let again: Vec<_> = state
        .drain()
        .into_iter()
        .map(|read| read.resource)
        .collect();
    assert!(again.contains(&Resource::Activity), "{}", again.len());
    assert!(again.contains(&Resource::Threads), "{}", again.len());
}
