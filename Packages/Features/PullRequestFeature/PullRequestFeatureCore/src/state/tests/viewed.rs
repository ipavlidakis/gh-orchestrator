use super::*;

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
