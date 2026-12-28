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
    let [Effect::RefreshDashboard { id: refresh, .. }] = state.dispatch(Event::Refresh)[..] else {
        panic!("expected one refresh");
    };
    let change = state.dispatch(Event::ChangeSettings(SettingsChange::Category(
        Category::ReviewRequested,
    )));
    let second = feed(&change);
    assert_eq!(second.category, Category::ReviewRequested);
    assert!(matches!(change.as_slice(), [
        Effect::Cancel(cancelled), Effect::StopDashboard(old),
        Effect::WatchDashboard { .. }, Effect::SaveSettings { .. },
    ] if *cancelled == refresh && *old == first));
    assert!(state.visible_rows().is_empty());
    assert!(!state.has_snapshot());
    assert!(
        state
            .dispatch(ready(first, 20, vec![authored.clone()]))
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
