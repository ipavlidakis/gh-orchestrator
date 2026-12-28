use super::*;

/// Answers the later activity pages, which load on their own, and returns the other reads.
fn settle(state: &mut State) -> Vec<Read> {
    let (activity, rest) = state
        .drain()
        .into_iter()
        .partition(|read| read.resource == Resource::Activity && read.after.is_some());
    run(activity, state);
    rest
}

#[test]
fn files_reuses_the_completed_or_pending_first_page() {
    for (suffix, select_before_reply) in [("", false), ("/checks", true)] {
        let mut state = open(suffix);
        let initial = state.drain();
        assert!(initial.iter().all(|read| read.resource != Resource::Files));
        run(initial, &mut state);
        let reads = settle(&mut state);
        let [catalog] = reads.as_slice() else {
            panic!("expected one prefetched page")
        };
        assert_eq!(catalog.resource, Resource::Files);
        assert!(catalog.after.is_none());

        if select_before_reply {
            state.select_section(Section::Files);
            assert!(state.loading(&Resource::Files));
            assert!(state.drain().is_empty());
        }
        run(reads, &mut state);
        assert_eq!(state.files.rows.len(), 2);
        assert_eq!(state.files.paging.next.as_deref(), Some("files-2"));
        if !select_before_reply {
            assert!(state.drain().is_empty());
            state.select_section(Section::Files);
        }
        let details = state.drain();
        assert_eq!(
            details
                .iter()
                .map(|read| &read.resource)
                .collect::<Vec<_>>(),
            [&Resource::FileThreads, &Resource::Patch]
        );
        state.select_section(Section::Conversation);
        next_batch(&mut state);
        state.select_section(Section::Files);
        assert!(settle(&mut state).is_empty());

        state.next(Resource::Files);
        let more = find(&mut state, &Resource::Files);
        assert_eq!(more.after.as_deref(), Some("files-2"));
        run(vec![more], &mut state);
        assert_eq!(state.files.rows.len(), 3);
    }
}

#[test]
fn prefetch_requires_a_revision_but_opening_files_can_recover_independently() {
    let mut state = open("");
    for read in state.drain() {
        let mut reply = response(&read);
        if read.resource == Resource::Summary {
            reply["baseRefOid"] = Value::Null;
        }
        state.complete(read, Ok(reply));
    }
    assert!(settle(&mut state).is_empty());
    state.select_section(Section::Files);
    let catalog = find(&mut state, &Resource::Files);
    run(vec![catalog], &mut state);
    assert_eq!(state.files.rows.len(), 2);
}

#[test]
fn failed_prefetch_is_local_and_files_selection_retries_it() {
    let mut state = open("");
    next_batch(&mut state);
    let prefetch = settle(&mut state).remove(0);
    assert_eq!(prefetch.resource, Resource::Files);
    state.complete(prefetch.clone(), Err(BackendFailure::Unavailable));
    assert_eq!(state.errors.len(), 1);
    assert!(state.errors.contains_key(&Resource::Files));
    assert!(state.summary.is_some());
    assert!(state.activity.paging.loaded);
    assert!(state.drain().is_empty());
    state.refresh();
    next_batch(&mut state);
    assert!(settle(&mut state).is_empty());

    state.select_section(Section::Files);
    let retry = find(&mut state, &Resource::Files);
    run(vec![prefetch], &mut state);
    assert!(state.files.rows.is_empty());
    assert!(state.loading(&Resource::Files));
    run(vec![retry], &mut state);
    assert_eq!(state.files.rows.len(), 2);
    assert!(state.errors.is_empty());
}

#[test]
fn new_summary_revision_discards_an_in_flight_catalog_before_restarting() {
    for continuation in [false, true] {
        let mut state = open("");
        next_batch(&mut state);
        if continuation {
            next_batch(&mut state);
            state.next(Resource::Files);
        }
        let old_page = find(&mut state, &Resource::Files);
        state.refresh();
        let summary = find(&mut state, &Resource::Summary);
        let mut fresh = response(&summary);
        fresh["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
        state.complete(summary, Ok(fresh.clone()));
        assert!(state.loading(&Resource::Files));
        assert!(
            state
                .drain()
                .iter()
                .all(|read| read.resource != Resource::Files)
        );
        run(vec![old_page], &mut state);
        assert!(state.files.rows.is_empty());
        let retry = find(&mut state, &Resource::Files);
        assert!(retry.after.is_none());
        let mut page = response(&retry);
        page["headRefOid"] = fresh["headRefOid"].clone();
        state.complete(retry, Ok(page));
        assert_eq!(
            state.revision,
            state.summary.as_ref().and_then(Summary::revision)
        );
        assert!(state.drain().is_empty());
    }
}

#[test]
fn refreshing_files_can_join_the_initial_catalog_read() {
    let mut state = open("");
    next_batch(&mut state);
    let catalog = find(&mut state, &Resource::Files);
    state.select_section(Section::Files);
    state.refresh();
    let reads = state.drain();
    assert!(matches!(reads.as_slice(), [read] if read.resource == Resource::Summary));
    run(reads, &mut state);
    run(vec![catalog], &mut state);
    assert_eq!(state.files.rows.len(), 2);
    assert!(!state.loading(&Resource::Files));
    assert!(state.loading(&Resource::Patch));
}

#[test]
fn conversation_refresh_on_the_same_revision_keeps_the_prefetched_catalog() {
    let mut state = open("");
    let requests = state.drain();
    assert_eq!(
        requests
            .iter()
            .map(|read| &read.resource)
            .collect::<Vec<_>>(),
        [
            &Resource::Summary,
            &Resource::Checks,
            &Resource::Activity,
            &Resource::Threads,
            &Resource::ReviewRequests,
            &Resource::ProjectItems
        ]
    );
    run(requests, &mut state);
    let catalog = settle(&mut state);
    assert!(matches!(catalog.as_slice(), [read] if read.resource == Resource::Files));
    run(catalog, &mut state);
    assert!(state.drain().is_empty());
    let first = state.checks.rows.rows.len();
    assert!(first > 0);
    state.refresh();
    assert_eq!(state.checks.rows.rows.len(), first);
    assert_eq!(
        state
            .drain()
            .iter()
            .map(|read| &read.resource)
            .collect::<Vec<_>>(),
        [
            &Resource::Summary,
            &Resource::Checks,
            &Resource::Activity,
            &Resource::ReviewRequests,
            &Resource::ProjectItems,
            &Resource::Threads
        ]
    );
}
