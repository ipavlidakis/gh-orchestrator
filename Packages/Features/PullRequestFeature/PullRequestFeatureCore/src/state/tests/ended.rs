use super::*;
use crate::{review::Phase, sheet::sheet, state::ENDED};

#[test]
fn an_ended_session_sends_nothing_and_keeps_the_text() {
    let mut state = open("");
    next_batch(&mut state);
    state.drain();
    state.open_comment();
    state.writes.edit_body("Keep me".into());
    let attempt = state.submit_review_draft().unwrap();
    state.end_session();
    // The change on its way gets no answer, and no check can be made.
    assert_eq!(state.writes.phase(), Some(Phase::Uncertain));
    assert_eq!(state.writes.drafts(), ["Keep me"]);
    assert_eq!(state.comment_block(), Some(ENDED));
    assert_eq!(sheet(&state)["message"], ENDED);
    assert_eq!(sheet(&state)["check"], false);
    assert_eq!(sheet(&state)["canSubmit"], false);
    state.writes.reject(attempt.id, "late".into());
    assert!(state.submit_review_draft().is_none());
    assert!(!state.file_viewed_available());
}
