use super::*;

#[test]
fn conversation_checks_fail_and_recover_with_only_explicit_retries() {
    let mut state = open("");
    for read in state.drain() {
        if read.resource == Resource::Checks {
            state.complete(read, Err(BackendFailure::Unavailable));
        } else {
            run(vec![read], &mut state);
        }
    }
    next_batch(&mut state);
    assert!(state.errors.contains_key(&Resource::Checks));
    state.select_section(Section::Checks);
    state.select_section(Section::Conversation);
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let first = find(&mut state, &Resource::Checks);
    run(vec![first], &mut state);
    let initial_count = state.checks.rows.rows.len();
    assert!(initial_count > 0);
    assert!(state.drain().is_empty());

    state.next(Resource::Checks);
    let page = find(&mut state, &Resource::Checks);
    assert_eq!(page.after.as_deref(), Some("checks-2"));
    state.complete(page, Err(BackendFailure::Unavailable));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.errors.contains_key(&Resource::Checks));
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let refresh = find(&mut state, &Resource::Checks);
    assert!(refresh.after.is_none());
    state.complete(refresh, Err(BackendFailure::Unavailable));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let retry = find(&mut state, &Resource::Checks);
    run(vec![retry], &mut state);
    assert!(!state.errors.contains_key(&Resource::Checks));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.drain().is_empty());
}

#[test]
fn checks_head_mismatch_retry_waits_for_current_summary() {
    for section in [Section::Conversation, Section::Checks] {
        let mut state = open("");
        let initial = state.drain();
        run(initial, &mut state);
        state.select_section(section);
        let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";

        state.refresh_checks();
        let mismatched = find(&mut state, &Resource::Checks);
        let mut checks = response(&mismatched);
        checks["headRefOid"] = json!(head);
        checks["actionsReference"]["head"] = json!(head);
        checks["checks"]["nodes"][0]["name"] = json!("New head check");
        state.complete(mismatched.clone(), Ok(checks.clone()));
        assert_ne!(state.checks.head.as_deref(), Some(head));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let summary = find(&mut state, &Resource::Summary);
        state.refresh_checks();
        state.next(Resource::Checks);
        state.complete(mismatched, Ok(checks.clone()));
        assert!(state.loading(&Resource::Checks));
        assert!(state.drain().is_empty());
        state.complete(summary.clone(), Err(BackendFailure::Unavailable));
        assert!(state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let retry = find(&mut state, &Resource::Summary);
        let mut fresh = response(&retry);
        fresh["headRefOid"] = json!(head);
        state.complete(summary, Ok(fresh.clone()));
        assert!(state.drain().is_empty());
        state.complete(retry, Ok(fresh));
        let first = find(&mut state, &Resource::Checks);
        assert!(first.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(first, Ok(checks));
        assert_eq!(state.checks.head.as_deref(), Some(head));
        assert_eq!(state.checks.rows.rows[0].name, "New head check");
        assert!(!state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());
    }
}

#[test]
fn checks_mismatch_during_toolbar_refresh_reuses_compatible_summary() {
    for (retained_page, inline_retry) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let mut state = open("");
        for read in state.drain() {
            if read.resource == Resource::Checks && !retained_page {
                state.complete(read, Err(BackendFailure::Unavailable));
            } else {
                run(vec![read], &mut state);
            }
        }
        next_batch(&mut state);
        state.select_section(Section::Checks);
        state.refresh();
        let reads = state.drain();
        let [summary, checks] = reads.as_slice() else {
            panic!("expected Summary and Checks");
        };
        let mut fresh = response(summary);
        let mut page = response(checks);
        let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";
        fresh["headRefOid"] = json!(head);
        page["headRefOid"] = json!(head);
        let old_count = state.checks.rows.rows.len();

        state.complete(checks.clone(), Ok(page.clone()));
        assert_eq!(state.checks.rows.rows.len(), old_count);
        if inline_retry {
            state.refresh_checks();
        }
        assert!(state.drain().is_empty());
        state.complete(summary.clone(), Ok(fresh));
        let first = find(&mut state, &Resource::Checks);
        assert!(first.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(first, Err(BackendFailure::Unavailable));
        assert!(state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let retry = find(&mut state, &Resource::Checks);
        assert!(retry.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(retry, Ok(page));
        assert_eq!(state.checks.head.as_deref(), Some(head));
        assert!(state.drain().is_empty());
    }
}

#[test]
fn checks_mismatch_during_toolbar_refresh_rejects_joined_old_summary() {
    let mut state = open("");
    let initial = state.drain();
    run(initial, &mut state);
    next_batch(&mut state);
    state.select_section(Section::Checks);
    state.refresh();
    let reads = state.drain();
    let [summary, checks] = reads.as_slice() else {
        panic!("expected Summary and Checks");
    };
    let mut page = response(checks);
    let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";
    page["headRefOid"] = json!(head);
    let old_count = state.checks.rows.rows.len();
    state.complete(checks.clone(), Ok(page.clone()));
    state.refresh_checks();
    assert!(state.drain().is_empty());
    state.complete(summary.clone(), Ok(response(summary)));
    assert!(state.drain().is_empty());
    assert!(state.errors.contains_key(&Resource::Checks));
    assert!(!state.loading(&Resource::Checks));
    assert_eq!(state.checks.rows.rows.len(), old_count);

    state.refresh_checks();
    let current = find(&mut state, &Resource::Summary);
    let mut fresh = response(&current);
    fresh["headRefOid"] = json!(head);
    state.complete(summary.clone(), Ok(fresh.clone()));
    assert!(state.loading(&Resource::Checks));
    assert!(state.drain().is_empty());
    state.complete(current, Ok(fresh));
    let first = find(&mut state, &Resource::Checks);
    assert!(first.after.is_none());
    assert!(state.drain().is_empty());
    state.complete(first, Ok(page));
    assert_eq!(state.checks.head.as_deref(), Some(head));
    assert!(!state.errors.contains_key(&Resource::Checks));
    assert!(state.drain().is_empty());
}

#[test]
fn summary_first_checks_refresh_can_confirm_the_same_head_on_a_new_ticket() {
    for retained_page in [false, true] {
        let mut state = open("");
        for read in state.drain() {
            if read.resource == Resource::Checks && !retained_page {
                state.complete(read, Err(BackendFailure::Unavailable));
            } else {
                run(vec![read], &mut state);
            }
        }
        next_batch(&mut state);
        state.select_section(Section::Checks);
        assert!(state.drain().is_empty());
        state.refresh();
        let reads = state.drain();
        let [summary, checks] = reads.as_slice() else {
            panic!("expected Summary and Checks");
        };
        let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";
        let mut fresh = response(summary);
        fresh["headRefOid"] = json!(head);
        state.complete(summary.clone(), Ok(fresh.clone()));
        let mut queued = state.drain();
        let catalog = queued.remove(0);
        assert_eq!(catalog.resource, Resource::Files);
        let mut files = response(&catalog);
        files["headRefOid"] = json!(head);
        state.complete(catalog, Ok(files));
        state.complete(checks.clone(), Ok(response(checks)));

        let first = if retained_page {
            assert!(!state.errors.contains_key(&Resource::Checks));
            let [check] = queued.as_slice() else {
                panic!("expected a fresh Checks read")
            };
            assert_eq!(check.resource, Resource::Checks);
            check.clone()
        } else {
            assert!(queued.is_empty());
            assert!(state.checks.head.is_none());
            assert!(state.errors.contains_key(&Resource::Checks));
            assert!(state.drain().is_empty());
            state.refresh_checks();
            let retry = find(&mut state, &Resource::Summary);
            state.refresh_checks();
            state.next(Resource::Checks);
            state.complete(summary.clone(), Ok(fresh.clone()));
            assert!(state.loading(&Resource::Checks));
            assert!(state.drain().is_empty());
            state.complete(retry, Ok(fresh));
            find(&mut state, &Resource::Checks)
        };

        assert!(first.after.is_none());
        assert_ne!(first.ticket, checks.ticket);
        assert!(state.drain().is_empty());
        state.complete(first, Err(BackendFailure::Unavailable));
        assert!(state.drain().is_empty());
        state.refresh_checks();
        let retry = find(&mut state, &Resource::Checks);
        assert!(state.drain().is_empty());
        let mut page = response(&retry);
        page["headRefOid"] = json!(head);
        page["actionsReference"]["head"] = json!(head);
        state.complete(retry, Ok(page));
        assert_eq!(state.checks.head.as_deref(), Some(head));
        assert!(!state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());
    }
}
