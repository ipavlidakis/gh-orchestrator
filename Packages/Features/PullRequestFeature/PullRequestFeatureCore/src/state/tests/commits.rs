use super::*;
use crate::fixture::COMMITS;

fn loaded() -> State {
    let mut state = open("/files");
    for _ in 0..4 {
        next_batch(&mut state);
    }
    state
}

fn paths(state: &State) -> Vec<&str> {
    state
        .files
        .rows
        .iter()
        .map(|file| file.path.as_str())
        .collect()
}

#[test]
fn a_commit_has_its_own_diff_without_writes_and_the_full_diff_stays() {
    let mut state = loaded();
    let full: Vec<String> = paths(&state).into_iter().map(str::to_owned).collect();
    let patches = state.patches.len();
    assert!(
        state.drain().is_empty(),
        "the list is read only when asked for"
    );

    state.load_commits();
    next_batch(&mut state);
    let listed: Vec<_> = state.commits.rows.iter().map(|row| &*row.sha).collect();
    assert_eq!(listed, [COMMITS[2], COMMITS[1], COMMITS[0]], "newest first");

    state.choose_commit(Some(COMMITS[0]));
    assert!(
        state.shown().files.rows.is_empty(),
        "never the full diff under a commit"
    );
    next_batch(&mut state);
    let shown = state.shown();
    assert_eq!(shown.files.rows.len(), 2);
    assert_eq!(shown.patches.len(), 2);
    assert!(!shown.file_viewed_available() && !shown.file_actions_available());
    assert_eq!(
        (state.files.rows.len(), state.patches.len()),
        (full.len(), patches)
    );

    // An empty commit has a diff without files.
    state.choose_commit(Some(COMMITS[2]));
    next_batch(&mut state);
    assert!(state.commits.choice.as_ref().unwrap().loaded && state.shown().files.rows.is_empty());
    state.choose_commit(None);
    assert!(std::ptr::eq(state.shown(), &state));
    assert_eq!(paths(&state), full);
}

#[test]
fn a_late_answer_of_an_earlier_choice_is_dropped_and_a_failed_read_can_repeat() {
    let mut state = loaded();
    state.choose_commit(Some(COMMITS[0]));
    let late = find(&mut state, &Resource::CommitFiles);
    state.choose_commit(Some(COMMITS[2]));
    let current = find(&mut state, &Resource::CommitFiles);
    let reply = response(&late);
    state.complete(late, Ok(reply));
    assert!(!state.commits.choice.as_ref().unwrap().loaded);

    state.complete(current, Err(BackendFailure::Unavailable));
    assert_eq!(
        state.errors[&Resource::CommitFiles],
        "The commit could not be loaded."
    );
    state.load_commit();
    next_batch(&mut state);
    assert!(state.commits.choice.as_ref().unwrap().loaded);
}

#[test]
fn a_commit_that_a_force_push_removed_falls_back_to_all_commits() {
    let mut state = loaded();
    let gone = "4444444444444444444444444444444444444444";
    state.choose_commit(Some(gone));
    next_batch(&mut state);
    state.load_commits();
    next_batch(&mut state);
    assert!(state.commits.choice.is_none());
}
