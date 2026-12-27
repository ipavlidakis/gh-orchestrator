use super::*;

#[test]
fn save_is_serialized_and_retries_the_latest_document_after_failure() {
    let mut state = Frontend::new(SettingsDocument::new());
    let first = state.dispatch(Event::ChangeSettings(SettingsChange::StartAtLogin(true)));
    let (first_id, first_bytes) = save(&first);
    assert!(
        SettingsDocument::decode(first_bytes)
            .unwrap()
            .settings()
            .start_at_login
    );
    assert!(
        state
            .dispatch(Event::ChangeSettings(
                SettingsChange::AutomaticallyCheckForUpdates(false)
            ))
            .is_empty()
    );
    assert!(
        state
            .dispatch(Event::SettingsSaved {
                id: RequestId(999),
                result: Ok(())
            })
            .is_empty()
    );
    assert!(
        state
            .dispatch(Event::SettingsSaved {
                id: first_id,
                result: Err("Read-only profile".into())
            })
            .is_empty()
    );
    assert_eq!(state.settings_error(), Some("Read-only profile"));
    assert!(state.settings_pending());
    let retry = state.dispatch(Event::RetrySave);
    let (retry_id, latest) = save(&retry);
    assert_ne!(first_id, retry_id);
    let saved = SettingsDocument::decode(latest).unwrap();
    assert!(saved.settings().start_at_login);
    assert!(!saved.settings().automatically_check_for_updates);
    assert!(
        state
            .dispatch(Event::ChangeSettings(SettingsChange::OpenDestination(
                OpenDestination::InApp
            )))
            .is_empty()
    );
    let next = state.dispatch(Event::SettingsSaved {
        id: retry_id,
        result: Ok(()),
    });
    let (next_id, latest) = save(&next);
    assert_eq!(
        SettingsDocument::decode(latest)
            .unwrap()
            .settings()
            .open_destination,
        OpenDestination::InApp
    );
    assert!(
        state
            .dispatch(Event::SettingsSaved {
                id: first_id,
                result: Ok(())
            })
            .is_empty()
    );
    assert!(state.settings_pending());
    assert!(
        state
            .dispatch(Event::SettingsSaved {
                id: next_id,
                result: Ok(())
            })
            .is_empty()
    );
    assert!(!state.settings_pending());
    assert_eq!(state.settings_error(), None);
}

#[test]
fn preferences_route_exact_links_and_dock_tracks_real_window_visibility() {
    let (mut state, scope) = dashboard();
    let listed = row("Example/App", 1, 10);
    state.dispatch(ready(scope, 0, vec![listed.clone()]));
    assert_eq!(
        state.dispatch(Event::OpenPullRequest(listed.address.clone())),
        [Effect::OpenBrowser(listed.url.clone())]
    );
    state.dispatch(Event::ChangeSettings(SettingsChange::OpenDestination(
        OpenDestination::InApp,
    )));
    assert_eq!(
        state.dispatch(Event::OpenPullRequest(listed.address.clone())),
        [Effect::OpenViewer {
            address: listed.address,
            original_url: listed.url,
        }]
    );
    let exact = "https://github.com/Example/App/actions/runs/99/attempts/2?x=y#step:1:4".to_owned();
    assert_eq!(
        state.dispatch(Event::OpenGitHub(exact.clone())),
        [Effect::OpenBrowser(exact)]
    );

    assert_eq!(
        state.dispatch(Event::ChangeSettings(SettingsChange::HideDockIcon(true))),
        [Effect::SetDockVisible(false)]
    );
    state.dispatch(Event::DashboardVisibility(true));
    assert_eq!(
        state.dispatch(Event::OpenSettings),
        [Effect::DismissDashboard, Effect::ShowSettings]
    );
    assert!(!state.dock_visible());
    assert_eq!(
        state.dispatch(Event::UtilityWindowsVisible(1)),
        [Effect::SetDockVisible(true)]
    );
    assert!(state.dispatch(Event::UtilityWindowsVisible(2)).is_empty());
    assert!(state.dispatch(Event::UtilityWindowsVisible(1)).is_empty());
    assert_eq!(
        state.dispatch(Event::UtilityWindowsVisible(0)),
        [Effect::SetDockVisible(false)]
    );
}

#[test]
fn review_comments_preserve_the_destination_without_dashboard_reads() {
    let (mut state, scope) = dashboard();
    let mut listed = row("Example/App", 1, 10);
    listed.reference = None;
    assert!(state.dispatch(Event::DashboardVisibility(true)).is_empty());
    assert!(
        state
            .dispatch(ready(scope, 0, vec![listed.clone()]))
            .is_empty()
    );
    assert!(state.expanded_checks().is_none());

    let exact = format!("{}/files?diff=split#discussion_r42", listed.url);
    let activate = |thread_url| Event::OpenReviewComments {
        address: listed.address.clone(),
        thread_url,
    };
    assert_eq!(
        state.dispatch(activate(None)),
        [Effect::OpenBrowser(listed.url.clone())]
    );
    assert_eq!(
        state.dispatch(activate(Some(exact.clone()))),
        [Effect::OpenBrowser(exact.clone())]
    );

    state.dispatch(Event::ChangeSettings(SettingsChange::OpenDestination(
        OpenDestination::InApp,
    )));
    for (thread_url, original_url) in [(None, listed.url.clone()), (Some(exact.clone()), exact)] {
        assert_eq!(
            state.dispatch(activate(thread_url)),
            [Effect::OpenViewer {
                address: listed.address.clone(),
                original_url,
            }]
        );
    }

    assert!(state.expanded_checks().is_none());
    assert!(state.dispatch(ready(scope, 1, vec![])).is_empty());
    assert!(state.dispatch(activate(None)).is_empty());
}

#[test]
fn saved_sort_orders_apply_to_sections_and_rows_without_backend_work() {
    let (mut state, scope) = dashboard();
    state.dispatch(ready(
        scope,
        0,
        vec![
            row("Example/Tools", 1, 10),
            row("Example/App", 2, 20),
            row("Example/App", 3, 30),
        ],
    ));
    let effects = state.dispatch(Event::ChangeSettings(SettingsChange::RepositorySort(
        RepositorySort::NameDescending,
    )));
    assert!(matches!(effects.as_slice(), [Effect::SaveSettings { .. }]));
    let effects = state.dispatch(Event::ChangeSettings(SettingsChange::PullRequestSort(
        PullRequestSort::CreatedNewestFirst,
    )));
    assert!(effects.is_empty());
    let sections = state.visible_sections();
    assert_eq!(sections[0].repository.name(), "Tools");
    assert_eq!(sections[1].repository.name(), "App");
    assert_eq!(
        sections[1]
            .rows
            .iter()
            .map(|row| row.address.number)
            .collect::<Vec<_>>(),
        [3, 2]
    );
}

#[test]
fn dashboard_sorts_numbered_titles_repositories_and_teams() {
    let (mut state, scope) = dashboard();
    let mut fix_ten = row("Team2/repo2", 1, 10);
    fix_ten.title = "Fix 10".into();
    let mut fix_two = row("Team2/repo2", 2, 20);
    fix_two.title = "Fix 2".into();
    let mut fix_two_again = row("Team2/repo2", 3, 30);
    fix_two_again.title = "fix 02".into();
    state.dispatch(ready(
        scope,
        0,
        vec![
            fix_ten,
            fix_two,
            fix_two_again,
            row("Team2/repo10", 4, 40),
            row("Team10/repo2", 5, 50),
        ],
    ));

    let sections = state.visible_sections();
    let repo_two = sections
        .iter()
        .find(|section| section.repository.id() == "team2/repo2")
        .expect("listed repository");
    assert_eq!(
        repo_two
            .rows
            .iter()
            .map(|row| row.address.number)
            .collect::<Vec<_>>(),
        [3, 2, 1]
    );

    for (sort, expected) in [
        (
            RepositorySort::NameAscending,
            ["team10/repo2", "team2/repo2", "team2/repo10"],
        ),
        (
            RepositorySort::NameDescending,
            ["team2/repo10", "team10/repo2", "team2/repo2"],
        ),
        (
            RepositorySort::TeamAscending,
            ["team2/repo10", "team2/repo2", "team10/repo2"],
        ),
        (
            RepositorySort::TeamDescending,
            ["team10/repo2", "team2/repo10", "team2/repo2"],
        ),
    ] {
        let effects = state.dispatch(Event::ChangeSettings(SettingsChange::RepositorySort(sort)));
        assert!(
            effects
                .iter()
                .all(|effect| matches!(effect, Effect::SaveSettings { .. }))
        );
        let ids = state
            .visible_sections()
            .iter()
            .map(|section| section.repository.id())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected);
    }
}

#[test]
fn scoped_baseline_can_seed_rows_and_cancelling_poll_restores_partial_status() {
    let (mut state, scope) = dashboard();
    let listed = row("Example/App", 1, 10);
    let rejected = row("Example/App", 2, 20);
    assert!(
        state
            .dispatch(Event::DashboardUpdate {
                scope,
                sequence: 0,
                refreshed_at_ms: Some(1_000),
                snapshot: DashboardSnapshot::Loading {
                    last_good: vec![listed.clone()]
                },
            })
            .is_empty()
    );
    assert_eq!(state.visible_rows(), [&listed]);
    assert_eq!(state.dashboard().refreshed_at_ms(), Some(1_000));
    let warnings = vec![DashboardWarning {
        address: Some(listed.address.clone()),
        message: "Some checks were withheld".into(),
    }];
    state.dispatch(Event::DashboardUpdate {
        scope,
        sequence: 1,
        refreshed_at_ms: Some(2_000),
        snapshot: DashboardSnapshot::Ready {
            rows: vec![listed.clone()],
            warnings: warnings.clone(),
        },
    });
    state.dispatch(Event::DashboardUpdate {
        scope,
        sequence: 2,
        refreshed_at_ms: Some(2_000),
        snapshot: DashboardSnapshot::Loading {
            last_good: vec![rejected],
        },
    });
    state.dispatch(failed(scope, 3, BackendFailure::Cancelled));
    assert_eq!(state.visible_rows(), [&listed]);
    assert_eq!(state.dashboard().refreshed_at_ms(), Some(2_000));
    assert_eq!(
        state.dashboard_status(),
        &DashboardStatus::Fresh { warnings }
    );
}

#[test]
fn notification_clicks_keep_the_exact_destination_even_before_dashboard_load() {
    let mut frontend = Frontend::new(SettingsDocument::new());
    let comment = "https://github.com/fixture/project/pull/42?from=alert#discussion_r123";
    assert_eq!(
        frontend.dispatch(Event::NotificationClicked(comment.into())),
        vec![Effect::OpenBrowser(comment.into())]
    );
    frontend.dispatch(Event::ChangeSettings(SettingsChange::OpenDestination(
        OpenDestination::InApp,
    )));
    let effects = frontend.dispatch(Event::NotificationClicked(comment.into()));
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenViewer { address, original_url }]
            if address.number == 42 && address.repository.id() == "fixture/project" && original_url == comment
    ));
    let job = "https://github.com/fixture/project/actions/runs/99/attempts/2#step:4:2";
    let unsupported = "https://github.com/fixture/project/pull/42/conflicts?from=alert#exact";
    for url in [job, unsupported] {
        assert_eq!(
            frontend.dispatch(Event::NotificationClicked(url.into())),
            vec![Effect::OpenBrowser(url.into())]
        );
    }
    assert!(
        frontend
            .dispatch(Event::NotificationClicked("file:///example".into()))
            .is_empty()
    );
}
