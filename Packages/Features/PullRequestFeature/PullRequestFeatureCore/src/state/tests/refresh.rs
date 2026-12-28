use super::*;
use crate::review::{Field, MergeAction, MergeMethod, Target};

/// A window whose five sections all loaded, now in `section`.
fn visited(section: Section) -> State {
    let mut state = open("");
    settle(&mut state);
    state.select_section(Section::Files);
    settle(&mut state);
    state.select_section(section);
    settle(&mut state);
    state
}

fn settle(state: &mut State) {
    for _ in 0..12 {
        next_batch(state);
    }
}

#[test]
fn one_command_reloads_every_loaded_section_once_from_any_section() {
    for section in [
        Section::Conversation,
        Section::Comments,
        Section::Checks,
        Section::Files,
        Section::Merge,
    ] {
        let mut state = visited(section);
        assert!(!state.refreshing());
        state.refresh_window();
        assert!(state.refreshing(), "{section:?}");
        let reads = state.drain();
        for resource in [
            Resource::Summary,
            Resource::Checks,
            Resource::Activity,
            Resource::Threads,
            Resource::Files,
        ] {
            let count = reads
                .iter()
                .filter(|read| read.resource == resource)
                .count();
            assert_eq!(count, 1, "{section:?} {resource:?}");
        }
        // A second press while the first one runs adds nothing.
        state.refresh_window();
        assert!(state.drain().is_empty(), "{section:?}");
        run(reads, &mut state);
        settle(&mut state);
        assert!(!state.refreshing(), "{section:?}");
        assert!(state.errors.is_empty(), "{section:?} {:?}", state.errors);
    }
}

#[test]
fn a_section_that_was_never_opened_stays_unloaded() {
    let mut state = open("/checks");
    settle(&mut state);
    state.refresh_window();
    let reads = state.drain();
    // The files load with every summary, so only the other two stay unloaded.
    assert!(
        !reads
            .iter()
            .any(|read| matches!(read.resource, Resource::Activity | Resource::Threads))
    );
}

#[test]
fn drafts_the_picker_and_a_confirmation_survive() {
    let mut state = visited(Section::Conversation);
    state.writes.open(Target::Reply("thread-3".into()));
    state.writes.edit_body("Unsent reply".into());
    state.refresh_window();
    settle(&mut state);
    let reply = Target::Reply("thread-3".into());
    assert_eq!(state.writes.composer, Some(reply.clone()));
    assert_eq!(state.writes.body(&reply), "Unsent reply");
    state.writes.dismiss();

    let summary = state.summary.as_mut().unwrap();
    summary.repository = serde_json::from_value(json!({"viewerPermission":"WRITE",
        "mergeCommitAllowed":true, "squashMergeAllowed":true, "rebaseMergeAllowed":true,
        "autoMergeAllowed":false}))
    .unwrap();
    summary.is_merge_queue_enabled = Some(false);
    summary.mergeable = "MERGEABLE".into();
    summary.merge_state_status = Some("CLEAN".into());
    let request = state
        .merge_request(MergeAction::Merge {}, MergeMethod::Squash, false)
        .unwrap();
    state.open_merge(request.clone());
    state.refresh_window();
    // The confirmation waits for the new state and cannot be sent yet.
    let sheet = crate::sheet::sheet(&state);
    assert_eq!(sheet["canSubmit"], false);
    assert_eq!(sheet["message"], "Loading the current state from GitHub…");
    settle(&mut state);
    assert_eq!(state.writes.composer, Some(Target::Merge(request)));
    state.writes.dismiss();

    let summary = state.summary.as_mut().unwrap();
    summary.repository = serde_json::from_value(json!({"viewerPermission":"WRITE",
        "mergeCommitAllowed":true, "squashMergeAllowed":true, "rebaseMergeAllowed":true,
        "autoMergeAllowed":false}))
    .unwrap();
    assert!(state.open_picker(Field::Reviewers, None));
    state.refresh_window();
    settle(&mut state);
    assert!(state.picker.as_ref().is_some_and(|picker| picker.open));
}

#[test]
fn a_second_reload_replaces_the_first_without_an_error() {
    let mut state = visited(Section::Conversation);
    state.refresh();
    let first = state.drain();
    state.refresh();
    let second = state.drain();
    for resource in [
        Resource::Summary,
        Resource::ReviewRequests,
        Resource::ProjectItems,
    ] {
        assert!(second.iter().any(|read| read.resource == resource));
    }
    for read in first {
        state.complete(read, Err(BackendFailure::Cancelled));
    }
    assert!(state.errors.is_empty(), "{:?}", state.errors);
    run(second, &mut state);
    settle(&mut state);
    assert!(state.errors.is_empty(), "{:?}", state.errors);
}
