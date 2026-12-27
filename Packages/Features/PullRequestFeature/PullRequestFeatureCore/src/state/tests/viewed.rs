use super::*;

#[test]
fn confirmed_viewed_survives_an_overlapping_files_refresh() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let path = "Tests/BranchCache/Fixtures/BranchCacheTests.swift";
    let mut sidebar = Sidebar::default();
    let mut check = |state: &State, viewed: bool| {
        sidebar.refresh(&state.files.rows, state.file_data_epoch, str::cmp);
        let file = state
            .files
            .rows
            .iter()
            .find(|file| file.path == path)
            .unwrap();
        assert_eq!(file.viewer_viewed_state == "VIEWED", viewed);
        assert_eq!(sidebar.viewed, usize::from(viewed));
        assert_eq!(state.is_collapsed(file), viewed);
        assert_eq!(state.file_viewed_error(), None);
    };

    check(&state, true);
    let Some(ViewedRequest::Write(unmark)) = state.begin_file_viewed(path) else {
        panic!("expected an unviewed mutation");
    };
    state.refresh();
    assert!(state.files.refresh.is_some());
    state.finish_file_viewed(&unmark, Some(false));
    check(&state, false);
    next_batch(&mut state);
    next_batch(&mut state);
    assert!(state.files.refresh.is_none());
    check(&state, false);
}

#[test]
fn confirmed_viewed_uses_the_accepted_catalog_during_partial_reads() {
    let mut state = open("/files");
    let reads = state.drain();
    for read in reads {
        if read.resource == Resource::Summary {
            state.complete(read, Err(BackendFailure::Unavailable));
        } else {
            let reply = response(&read);
            state.complete(read, Ok(reply));
        }
    }
    assert!(state.file_viewed_available());
    assert!(!state.file_actions_available());

    let path = "Tests/BranchCache/Fixtures/BranchCacheTests.swift";
    let Some(ViewedRequest::Write(unmark)) = state.begin_file_viewed(path) else {
        panic!("the issued file can be marked unviewed without Summary");
    };
    assert!(!unmark.desired);
    state.finish_file_viewed(&unmark, Some(false));
    assert!(state.expanded.contains(path));

    let Some(ViewedRequest::Write(mark)) = state.begin_file_viewed(path) else {
        panic!("the confirmed file can be marked viewed again");
    };
    assert!(mark.desired);
    state.finish_file_viewed(&mark, Some(true));
    assert!(state.collapsed.contains(path));

    state.refresh();
    assert!(!state.file_viewed_available());
    assert!(state.begin_file_viewed(path).is_none());
}

#[test]
fn confirmed_viewed_updates_disclosure_and_sidebar_while_failed_changes_keep_both() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let neighbor = "Sources/Branches.swift";
    state.focus_file(neighbor.into());
    next_batch(&mut state);
    let path = "Tests/BranchCache/Fixtures/BranchCacheTests.swift";
    assert!(state.patches.iter().any(|patch| patch.filename == path));

    let mut sidebar = Sidebar::default();
    let mut check = |state: &State, viewed: bool, collapsed: bool| {
        sidebar.refresh(&state.files.rows, state.file_data_epoch, str::cmp);
        let file = state
            .files
            .rows
            .iter()
            .find(|file| file.path == path)
            .unwrap();
        let sibling = state
            .files
            .rows
            .iter()
            .find(|file| file.path == neighbor)
            .unwrap();
        assert_eq!(file.viewer_viewed_state == "VIEWED", viewed);
        assert_eq!(sidebar.viewed, usize::from(viewed));
        assert_eq!(state.is_collapsed(file), collapsed);
        assert!(!state.is_collapsed(sibling));
    };

    check(&state, true, true);
    let Some(ViewedRequest::Write(denied)) = state.begin_file_viewed(path) else {
        panic!("expected an unviewed mutation");
    };
    state.reject_file_viewed(&denied, "Rejected".into(), false);
    assert_eq!(
        state.file_viewed_error(),
        Some(ViewedError {
            file: "BranchCacheTests.swift",
            message: "Rejected",
            needs_approval: false,
        })
    );
    check(&state, true, true);
    let Some(ViewedRequest::Write(restricted)) = state.begin_file_viewed(path) else {
        panic!("expected an unviewed mutation");
    };
    state.require_viewed_approval(&restricted);
    let error = state.file_viewed_error().unwrap();
    assert!(error.needs_approval);
    assert!(
        error
            .message
            .starts_with("The octo-labs organization hasn’t approved GHOrchestrator.")
    );
    check(&state, true, true);
    let Some(ViewedRequest::Write(unviewed)) = state.begin_file_viewed(path) else {
        panic!("expected an unviewed mutation");
    };
    check(&state, true, true);
    state.finish_file_viewed(&unviewed, Some(false));
    check(&state, false, false);

    let Some(ViewedRequest::Write(mismatch)) = state.begin_file_viewed(path) else {
        panic!("expected a viewed mutation");
    };
    state.finish_file_viewed(&mismatch, Some(false));
    check(&state, false, false);
    let Some(ViewedRequest::Write(viewed)) = state.begin_file_viewed(path) else {
        panic!("expected a viewed mutation");
    };
    state.finish_file_viewed(&viewed, Some(true));
    check(&state, true, true);

    state.toggle_file(path);
    check(&state, true, false);
    state.toggle_file(path);
    check(&state, true, true);
}
