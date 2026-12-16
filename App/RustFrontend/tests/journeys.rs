use gh_rust_frontend::checks::CheckStatus;
use gh_rust_frontend::{dashboard::*, frontend::*, settings::*};

const AUTHORITY: Authority = Authority([41; 16]);

fn row(repo: &str, number: u64, reference: u8) -> DashboardRow {
    DashboardRow {
        address: PullRequestAddress {
            repository: Repository::parse(repo).unwrap(),
            number,
        },
        title: format!("Change {number}"),
        url: format!("https://github.com/{repo}/pull/{number}"),
        author: Some("example".into()),
        is_draft: false,
        created_at_ms: Some(number as i64),
        updated_at_ms: Some(number as i64),
        review: ReviewVerdict::Required,
        mergeability: Mergeability::Unknown,
        verdict: CheckVerdict::Failed,
        reference: Some(DashboardReference([reference; 16])),
    }
}

fn feed(effects: &[Effect]) -> DashboardScope {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::WatchDashboard { scope, .. } => Some(*scope),
            _ => None,
        })
        .expect("watch dashboard")
}

fn save(effects: &[Effect]) -> (RequestId, &[u8]) {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::SaveSettings {
                id,
                relative_path,
                json,
            } => {
                assert_eq!(*relative_path, "GHOrchestrator/settings.json");
                Some((*id, json.as_slice()))
            }
            _ => None,
        })
        .expect("save settings")
}

fn checks(effects: &[Effect], target: u8, limit: u8) -> RequestId {
    let [
        Effect::ReadChecks {
            id,
            reference,
            check_limit,
            ..
        },
    ] = effects
    else {
        panic!("expected one lazy read, got {effects:?}");
    };
    assert_eq!(*check_limit, limit);
    assert_eq!(*reference, DashboardReference([target; 16]));
    *id
}

fn dashboard() -> (Frontend, DashboardScope) {
    let mut state = Frontend::new(SettingsDocument::new());
    let start = state.dispatch(Event::BackendChanged(BackendStatus::Ready(AUTHORITY)));
    let scope = feed(&start);
    assert_eq!(
        start,
        [Effect::WatchDashboard {
            scope,
            search_limit: 10,
            polling_seconds: 60
        }]
    );
    (state, scope)
}

fn ready(scope: DashboardScope, sequence: u64, rows: Vec<DashboardRow>) -> Event {
    Event::DashboardUpdate {
        scope,
        sequence,
        snapshot: DashboardSnapshot::Ready {
            rows,
            warnings: vec![],
        },
    }
}

fn failed(scope: DashboardScope, sequence: u64, failure: BackendFailure) -> Event {
    Event::DashboardUpdate {
        scope,
        sequence,
        snapshot: DashboardSnapshot::Stale {
            last_good: vec![],
            failure,
        },
    }
}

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
                snapshot: DashboardSnapshot::Loading {
                    last_good: vec![listed.clone()]
                },
            })
            .is_empty()
    );
    assert_eq!(state.visible_rows(), [&listed]);
    let warnings = vec![DashboardWarning {
        address: Some(listed.address.clone()),
        message: "Some checks were withheld".into(),
    }];
    state.dispatch(Event::DashboardUpdate {
        scope,
        sequence: 1,
        snapshot: DashboardSnapshot::Ready {
            rows: vec![listed.clone()],
            warnings: warnings.clone(),
        },
    });
    state.dispatch(Event::DashboardUpdate {
        scope,
        sequence: 2,
        snapshot: DashboardSnapshot::Loading {
            last_good: vec![rejected],
        },
    });
    state.dispatch(failed(scope, 3, BackendFailure::Cancelled));
    assert_eq!(state.visible_rows(), [&listed]);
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
