use super::*;

#[test]
fn same_category_failure_keeps_rows_and_focus_is_local_even_with_zero_watches() {
    let (mut state, scope) = dashboard();
    let authored = row("Example/App", 1, 10);
    let discovered = row("Other/Discovered", 2, 20);
    assert!(
        state
            .dispatch(ready(scope, 0, vec![authored, discovered.clone()]))
            .is_empty()
    );
    assert!(state.settings().repositories.is_empty());
    assert_eq!(
        state
            .available_repositories()
            .iter()
            .map(Repository::id)
            .collect::<Vec<_>>(),
        ["example/app", "other/discovered"]
    );
    let [
        Effect::RefreshDashboard {
            id,
            scope: refresh_scope,
        },
    ] = state.dispatch(Event::Refresh)[..]
    else {
        panic!("expected one refresh");
    };
    assert_eq!(refresh_scope, scope);
    assert!(state.dispatch(Event::Refresh).is_empty());
    let problem = BackendFailure::RateLimited {
        bucket: QuotaBucket::GraphQl,
        retry_at_ms: Some(999),
    };
    assert!(state.dispatch(failed(scope, 1, problem.clone())).is_empty());
    assert!(
        state
            .dispatch(Event::RefreshFinished { id, result: Ok(()) })
            .is_empty()
    );

    let focus = state.dispatch(Event::ChangeSettings(SettingsChange::Focus(Some(
        discovered.address.repository.clone(),
    ))));
    assert!(matches!(focus.as_slice(), [Effect::SaveSettings { .. }]));
    assert_eq!(state.visible_rows(), [&discovered]);
    assert!(state.has_snapshot());
    assert_eq!(state.dashboard_status(), &DashboardStatus::Failed(problem));
    let (_, settings) = save(&focus);
    assert_eq!(
        SettingsDocument::decode(settings)
            .unwrap()
            .settings()
            .focus
            .as_deref(),
        Some("other/discovered")
    );
    assert!(state.dispatch(Event::DashboardVisibility(true)).is_empty());
    assert!(state.dispatch(Event::DashboardVisibility(false)).is_empty());
    assert_eq!(state.visible_rows(), [&discovered]);
}

#[test]
fn category_changes_cancel_pending_work_and_fence_late_results_even_after_returning() {
    let (mut state, first) = dashboard();
    let authored = row("Example/App", 1, 10);
    assert!(
        state
            .dispatch(ready(first, 1, vec![authored.clone()]))
            .is_empty()
    );
    assert!(state.dispatch(Event::DashboardVisibility(true)).is_empty());
    let detail = checks(
        &state.dispatch(Event::ToggleChecks(authored.address.clone())),
        10,
        15,
    );
    let [Effect::RefreshDashboard { id: refresh, .. }] = state.dispatch(Event::Refresh)[..] else {
        panic!("expected one refresh");
    };
    let change = state.dispatch(Event::ChangeSettings(SettingsChange::Category(
        Category::ReviewRequested,
    )));
    let second = feed(&change);
    assert_eq!(second.category, Category::ReviewRequested);
    assert!(matches!(change.as_slice(), [
        Effect::Cancel(c1), Effect::Cancel(c2), Effect::StopDashboard(old),
        Effect::WatchDashboard { .. }, Effect::SaveSettings { .. },
    ] if *c1 == detail && *c2 == refresh && *old == first));
    assert!(state.visible_rows().is_empty());
    assert!(!state.has_snapshot());
    assert!(state.expanded_checks().is_none());
    assert!(
        state
            .dispatch(ready(first, 20, vec![authored.clone()]))
            .is_empty()
    );
    assert!(
        state
            .dispatch(Event::ChecksFinished {
                id: detail,
                result: Err(BackendFailure::AccessDenied)
            })
            .is_empty()
    );
    assert!(
        state
            .dispatch(Event::RefreshFinished {
                id: refresh,
                result: Err(BackendFailure::Unavailable)
            })
            .is_empty()
    );
    assert_eq!(state.dashboard_status(), &DashboardStatus::Loading);
    let review = row("Other/Review", 2, 20);
    assert!(
        state
            .dispatch(ready(second, 2, vec![review.clone()]))
            .is_empty()
    );
    assert!(
        state
            .dispatch(ready(second, 1, vec![authored.clone()]))
            .is_empty()
    );
    assert_eq!(state.visible_rows(), [&review]);

    let back = state.dispatch(Event::ChangeSettings(SettingsChange::Category(
        Category::Authored,
    )));
    let third = feed(&back);
    assert_ne!(third, first);
    assert_eq!(third.category, first.category);
    assert!(state.dispatch(ready(first, 99, vec![authored])).is_empty());
    assert!(state.dispatch(ready(second, 99, vec![review])).is_empty());
    assert!(state.visible_rows().is_empty());
    assert!(state.dispatch(ready(third, 0, vec![])).is_empty());
    assert!(state.has_snapshot());
}

#[test]
fn check_reads_are_retired_on_new_reference_limits_and_closed_panel() {
    let (mut state, scope) = dashboard();
    let before = row("Example/App", 4, 10);
    assert!(
        state
            .dispatch(ready(scope, 0, vec![before.clone()]))
            .is_empty()
    );
    state.dispatch(Event::DashboardVisibility(true));
    let first = checks(
        &state.dispatch(Event::ToggleChecks(before.address.clone())),
        10,
        15,
    );

    let after = row("Example/App", 4, 11);
    let update = state.dispatch(ready(scope, 1, vec![after.clone()]));
    assert_eq!(update[0], Effect::Cancel(first));
    let second = checks(&update[1..], 11, 15);
    let update = state.dispatch(Event::ChangeSettings(SettingsChange::QueryLimit(
        QueryLimit::CheckContexts,
        999,
    )));
    assert_eq!(update[0], Effect::Cancel(second));
    let third = checks(&update[1..2], 11, 100);
    assert!(matches!(update[2], Effect::SaveSettings { .. }));
    let details = CheckDetails {
        workflows: Vec::new(),
        entries: vec![CheckEntry {
            name: "Build".into(),
            status: CheckStatus::Failed,
            started_at_ms: Some(100),
            finished_at_ms: Some(180),
            context: Some("Build stopped".into()),
            url: Some("https://github.com/example/app/actions/runs/99/attempts/2#step:1:4".into()),
        }],
        is_complete: true,
    };
    for id in [first, second] {
        assert!(
            state
                .dispatch(Event::ChecksFinished {
                    id,
                    result: Ok(details.clone())
                })
                .is_empty()
        );
        assert_eq!(
            state.expanded_checks(),
            Some((&after.address, &CheckState::Loading))
        );
    }
    assert!(
        state
            .dispatch(Event::ChecksFinished {
                id: third,
                result: Ok(details.clone())
            })
            .is_empty()
    );
    assert_eq!(
        state.expanded_checks(),
        Some((&after.address, &CheckState::Ready(details)))
    );

    state.dispatch(Event::ToggleChecks(after.address.clone()));
    let open = checks(
        &state.dispatch(Event::ToggleChecks(after.address.clone())),
        11,
        100,
    );
    assert_eq!(
        state.dispatch(Event::DashboardVisibility(false)),
        [Effect::Cancel(open)]
    );
    assert!(
        state
            .dispatch(Event::ChecksFinished {
                id: open,
                result: Err(BackendFailure::Unavailable)
            })
            .is_empty()
    );
    assert!(state.expanded_checks().is_none());
    let reopen = checks(&state.dispatch(Event::DashboardVisibility(true)), 11, 100);
    assert_ne!(reopen, open);
}

#[test]
fn stale_details_keep_the_last_read_and_retired_replies_cannot_replace_it() {
    let (mut state, scope) = dashboard();
    let pr = row("Example/App", 7, 10);
    state.dispatch(ready(scope, 0, vec![pr.clone()]));
    state.dispatch(Event::DashboardVisibility(true));
    let first = checks(
        &state.dispatch(Event::ToggleChecks(pr.address.clone())),
        10,
        15,
    );
    let partial = CheckDetails {
        workflows: vec![],
        entries: vec![],
        is_complete: false,
    };
    state.dispatch(Event::ChecksFinished {
        id: first,
        result: Ok(partial.clone()),
    });
    state.dispatch(failed(scope, 1, BackendFailure::Unavailable));
    assert_eq!(
        state.expanded_checks(),
        Some((
            &pr.address,
            &CheckState::Stale {
                last_good: Some(partial.clone()),
                error: BackendFailure::Unavailable,
            }
        )),
    );
    let pending = checks(&state.dispatch(ready(scope, 2, vec![pr.clone()])), 10, 15);
    state.dispatch(Event::BackendChanged(BackendStatus::Ready(Authority(
        [16; 16],
    ))));
    state.dispatch(Event::ChecksFinished {
        id: pending,
        result: Ok(partial),
    });
    assert!(state.expanded_checks().is_none());
    assert!(state.visible_rows().is_empty());
}

#[test]
fn quiet_same_helper_replay_keeps_one_feed_and_replacement_gets_a_fresh_one() {
    let (mut state, old) = dashboard();
    let old_row = row("Example/App", 1, 10);
    assert!(
        state
            .dispatch(ready(old, 5, vec![old_row.clone()]))
            .is_empty()
    );
    assert!(
        state
            .dispatch(Event::BackendChanged(BackendStatus::Reconnecting(
                AUTHORITY
            )))
            .is_empty()
    );
    assert_eq!(state.visible_rows(), [&old_row]);
    assert!(state.dispatch(Event::Refresh).is_empty());
    assert!(
        state
            .dispatch(Event::BackendChanged(BackendStatus::Ready(AUTHORITY)))
            .is_empty()
    );
    assert!(state.dispatch(ready(old, 5, vec![])).is_empty());
    assert_eq!(state.visible_rows(), [&old_row]);

    let replacement = Authority([42; 16]);
    let effects = state.dispatch(Event::BackendChanged(BackendStatus::Ready(replacement)));
    let new_scope = feed(&effects);
    assert_eq!(new_scope.authority, replacement);
    assert_eq!(effects[0], Effect::StopDashboard(old));
    assert!(state.visible_rows().is_empty());
    assert!(state.dispatch(ready(old, 6, vec![old_row])).is_empty());
    assert!(
        state
            .dispatch(ready(new_scope, 0, vec![row("Example/App", 2, 11)]))
            .is_empty()
    );
    assert_eq!(state.visible_rows()[0].address.number, 2);
    assert_eq!(
        state.dispatch(Event::BackendChanged(BackendStatus::SignedOut)),
        [Effect::StopDashboard(new_scope)]
    );
    assert!(!state.has_snapshot());
}

#[test]
fn refresh_acknowledgement_cannot_replace_a_newer_snapshot() {
    let (mut state, scope) = dashboard();
    let [Effect::RefreshDashboard { id, .. }] = state.dispatch(Event::Refresh)[..] else {
        panic!("expected one refresh");
    };
    state.dispatch(ready(scope, 0, vec![]));
    state.dispatch(Event::RefreshFinished {
        id,
        result: Err(BackendFailure::Unavailable),
    });
    assert_eq!(
        state.dashboard_status(),
        &DashboardStatus::Fresh { warnings: vec![] }
    );
}
