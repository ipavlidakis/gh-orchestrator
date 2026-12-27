use super::*;
use gh_settings::SettingsDocument;

#[test]
fn catalog_reads_follow_selected_enabled_repository() {
    let first = Repository::parse("fixture/first").unwrap();
    let second = Repository::parse("fixture/second").unwrap();
    let mut document = SettingsDocument::decode(b"{}").unwrap();
    document.apply(SettingsChange::Repositories(vec![
        first.clone(),
        second.clone(),
    ]));
    let mut pane = Pane::default();
    let first_workflows = Query::Workflows(first.clone());
    assert!(!pane.can_load(&first_workflows, document.settings()));
    document.apply(
        pane.apply(
            Action::Edit(first.clone(), Edit::Watch),
            document.settings(),
        )
        .unwrap(),
    );
    assert!(pane.can_load(&first_workflows, document.settings()));
    assert!(pane.selected_workflows(document.settings()).is_some());
    pane.apply(Action::Select(second.clone()), document.settings());
    assert!(!pane.can_load(&first_workflows, document.settings()));
    assert!(pane.selected_workflows(document.settings()).is_none());
    assert_eq!(pane.selected(document.settings()), Some(&second));
    pane.invalidate_catalogs();
    assert!(NotificationRule::for_repository(document.settings(), &first).enabled);
}

#[test]
fn workflow_and_job_filters_survive_disabling_watch() {
    let repo = Repository::parse("fixture/project").unwrap();
    let workflow = Workflow {
        id: 1,
        name: "CI".into(),
        path: ".github/workflows/ci.yml".into(),
        state: "active".into(),
        html_url: None,
        badge_url: None,
    };
    let mut document = SettingsDocument::decode(br#"{"futureFixtureMarker":true}"#).unwrap();
    document.apply(SettingsChange::Repositories(vec![repo.clone()]));
    let mut pane = Pane::default();
    for edit in [
        Edit::Watch,
        Edit::Workflow("CI".into()),
        Edit::Job("CI".into(), "Build".into()),
    ] {
        let change = pane
            .apply(Action::Edit(repo.clone(), edit), document.settings())
            .unwrap();
        document.apply(change);
    }
    let workflows = Query::Workflows(repo.clone());
    let id = pane.begin(&workflows).unwrap();
    pane.finish(
        &workflows,
        id,
        Ok(Catalog::Workflows(vec![workflow.clone()])),
    );
    let jobs = Query::Jobs(repo.clone(), workflow);
    assert!(!pane.can_load(&jobs, document.settings()));
    pane.apply(Action::ToggleJobs, document.settings());
    pane.apply(Action::SelectWorkflow("ci".into()), document.settings());
    assert!(pane.can_load(&jobs, document.settings()));
    assert_eq!(
        pane.selected_jobs(document.settings()).unwrap().key(),
        jobs.key()
    );

    let queued_jobs = pane.begin(&jobs).unwrap();
    assert!(!pane.prepare_submission(&jobs, queued_jobs, false));
    let resumable = pane.resumable_catalogs(document.settings());
    assert_eq!(resumable.len(), 1);
    assert_eq!(resumable[0].key(), jobs.key());

    let change = pane
        .apply(Action::Edit(repo.clone(), Edit::Watch), document.settings())
        .unwrap();
    document.apply(change);
    let encoded = document.encode();
    assert!(String::from_utf8_lossy(&encoded).contains("futureFixtureMarker"));
    let restored = SettingsDocument::decode(&encoded).unwrap();
    let rule = NotificationRule::for_repository(restored.settings(), &repo);
    assert!(!rule.enabled);
    assert_eq!(rule.workflows, vec!["ci"]);
    assert_eq!(rule.jobs_by_workflow["ci"], vec!["build"]);
    assert!(!pane.can_load(&jobs, restored.settings()));
    assert!(pane.resumable_catalogs(restored.settings()).is_empty());
}

#[test]
fn retiring_a_catalog_request_preserves_retry_and_authority_restart() {
    let mut pane = Pane::default();
    let query = Query::Repositories;
    let first = pane.begin(&query).unwrap();
    pane.finish(&query, first, Err("Offline".into()));
    assert!(matches!(pane.catalog(""), Some(Load::Failed(_))));
    let retry = pane.begin(&query).unwrap();
    pane.retire(&query, first);
    assert!(pane.is_loading(&query, retry));
    pane.finish(&query, retry, Ok(Catalog::Repositories(Vec::new())));
    assert!(matches!(pane.catalog(""), Some(Load::Loaded(_))));

    assert!(pane.search("project").is_none());
    pane.invalidate_catalogs();
    assert_eq!(pane.search_text(), "project");
    assert!(matches!(pane.search("project"), Some(Query::Repositories)));
    let old = pane.begin(&query).unwrap();
    pane.retire_queued_catalogs();
    let current = pane.begin(&query).unwrap();
    pane.finish(&query, old, Err("Old account".into()));
    assert!(pane.is_loading(&query, current));
}

#[test]
fn reconnect_resumes_blocked_refresh_but_preserves_real_failure() {
    let document = SettingsDocument::decode(b"{}").unwrap();
    let mut pane = Pane::default();
    let query = Query::Repositories;
    let blocked = pane.begin(&query).unwrap();
    assert!(!pane.prepare_submission(&query, blocked, false));
    assert!(matches!(pane.catalog(""), Some(Load::WaitingForBackend(_))));
    assert_eq!(pane.resumable_catalogs(document.settings()).len(), 1);
    let resumed = pane.begin(&query).unwrap();
    assert!(pane.prepare_submission(&query, resumed, true));
    assert!(pane.resumable_catalogs(document.settings()).is_empty());
    assert!(pane.begin(&query).is_none());
    pane.finish(&query, resumed, Err("Request failed".into()));
    assert!(pane.resumable_catalogs(document.settings()).is_empty());
    assert!(pane.begin(&query).is_some());
}

#[test]
fn pane_switch_retires_queued_reads_and_keeps_submitted_reads() {
    let mut pane = Pane::default();
    let query = Query::Repositories;
    let queued = pane.begin(&query).unwrap();
    pane.retire_queued_catalogs();
    assert!(!pane.prepare_submission(&query, queued, true));
    let submitted = pane.begin(&query).unwrap();
    assert!(pane.prepare_submission(&query, submitted, true));
    pane.retire_queued_catalogs();
    assert!(pane.begin(&query).is_none());
    pane.finish(&query, submitted, Ok(Catalog::Repositories(Vec::new())));
    assert!(matches!(pane.catalog(""), Some(Load::Loaded(_))));

    let old_account = pane.begin(&query).unwrap();
    assert!(pane.prepare_submission(&query, old_account, true));
    pane.invalidate_catalogs();
    let new_account = pane.begin(&query).unwrap();
    pane.finish(&query, old_account, Err("Old account result".into()));
    assert!(pane.is_queued(&query, new_account));
}

#[test]
fn confirmation_and_search_do_not_replace_saved_membership() {
    let repo = Repository::parse("fixture/project").unwrap();
    let mut document = SettingsDocument::decode(b"{}").unwrap();
    document.apply(SettingsChange::Repositories(vec![repo.clone()]));
    let mut pane = Pane::default();
    let query = pane.search("TOOL").unwrap();
    let id = pane.begin(&query).unwrap();
    pane.finish(&query, id, Err("Fixture failure".into()));
    assert_eq!(pane.selected(document.settings()), Some(&repo));
    assert!(
        pane.apply(Action::Remove(repo.clone()), document.settings())
            .is_none()
    );
    pane.apply(Action::ConfirmRemoval(repo.clone()), document.settings());
    pane.apply(Action::CancelRemoval, document.settings());
    assert!(
        pane.apply(Action::Remove(repo.clone()), document.settings())
            .is_none()
    );
    pane.apply(Action::ConfirmRemoval(repo.clone()), document.settings());
    document.apply(
        pane.apply(Action::Remove(repo), document.settings())
            .unwrap(),
    );
    assert!(document.settings().repositories.is_empty());
}

fn check_offer(pane: &mut Pane, settings: &Settings) -> (Query, u64) {
    let query = Query::Repository(pane.offered_repository(settings).unwrap());
    assert!(pane.can_load(&query, settings));
    let id = pane.begin(&query).unwrap();
    assert!(pane.prepare_submission(&query, id, true));
    (query, id)
}

fn repository(name: &str) -> Repository {
    Repository::parse(name).unwrap()
}

#[test]
fn search_text_offers_only_a_valid_unlisted_repository() {
    let mut document = SettingsDocument::decode(b"{}").unwrap();
    let mut pane = Pane::default();
    let mut offer = |text: &str| {
        pane.search(text);
        pane.offered_repository(document.settings())
            .map(|repo| repo.full_name())
    };
    assert_eq!(offer("  Orbit/App "), Some("Orbit/App".into()));
    assert_eq!(offer("orbit/app.kit_2-x"), Some("orbit/app.kit_2-x".into()));
    for text in [
        "",
        "orbit",
        "orbit/",
        "/app",
        "orbit/app/pulls",
        "orbit/a b",
        "orbit/..",
        "./app",
        "orbit/app?page=2",
        "orbit/app#1",
        "orbit/%2e",
        "orbit/ápp",
        "https://github.com/orbit/app",
        &format!("orbit/{}", "a".repeat(101)),
    ] {
        assert_eq!(offer(text), None, "{text}");
    }

    // The listed match or the saved repository already covers another spelling.
    let query = Query::Repositories;
    let id = pane.begin(&query).unwrap();
    pane.finish(
        &query,
        id,
        Ok(Catalog::Repositories(vec![repository("Orbit/App")])),
    );
    document.apply(SettingsChange::Repositories(vec![repository(
        "Orbit/Saved",
    )]));
    for text in ["orbit/APP", "ORBIT/saved"] {
        pane.search(text);
        assert_eq!(pane.offered_repository(document.settings()), None);
    }
    pane.search("orbit/ap");
    assert!(pane.matches_search(&repository("Orbit/App")));
    assert!(pane.offered_repository(document.settings()).is_some());
}

#[test]
fn a_successful_check_adds_and_selects_the_canonical_repository_once() {
    let mut document = SettingsDocument::decode(b"{}").unwrap();
    let mut pane = Pane::default();
    // The offer does not depend on the repository list.
    let list = pane.search("orbit/app").unwrap();
    let id = pane.begin(&list).unwrap();
    let (query, check) = check_offer(&mut pane, document.settings());
    assert!(pane.begin(&query).is_none());
    pane.finish(&list, id, Err("Offline".into()));

    let add = pane
        .finish(
            &query,
            check,
            Ok(Catalog::Repository(repository("Orbit/App"))),
        )
        .unwrap();
    document.apply(pane.apply(add, document.settings()).unwrap());
    let saved = &document.settings().repositories;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].full_name(), "Orbit/App");
    assert_eq!(pane.selected(document.settings()), Some(&saved[0]));
    assert!(pane.offered_repository(document.settings()).is_none());
    assert!(
        pane.finish(
            &query,
            check,
            Ok(Catalog::Repository(repository("Orbit/App")))
        )
        .is_none()
    );
}

#[test]
fn a_failed_check_adds_nothing_and_can_be_retried() {
    let document = SettingsDocument::decode(b"{}").unwrap();
    let mut pane = Pane::default();
    pane.search("orbit/app");
    let (query, id) = check_offer(&mut pane, document.settings());
    assert!(pane.finish(&query, id, Err("Not found".into())).is_none());
    assert!(matches!(pane.catalog(&query.key()), Some(Load::Failed(_))));
    // Another spelling of the same repository keeps the result. Different text drops it.
    pane.search("Orbit/App");
    assert!(pane.catalog(&query.key()).is_some());
    check_offer(&mut pane, document.settings());
    pane.search("orbit/ap");
    assert!(pane.catalog(&query.key()).is_none());
}

#[test]
fn a_late_check_is_ignored_after_the_text_pane_or_account_changes() {
    let document = SettingsDocument::decode(b"{}").unwrap();
    let mut pane = Pane::default();
    let changes: [fn(&mut Pane); 3] = [
        |pane| {
            pane.search("orbit/other");
            pane.search("orbit/app");
        },
        Pane::retire_queued_catalogs,
        Pane::invalidate_catalogs,
    ];
    for change in changes {
        pane.search("orbit/app");
        let (query, id) = check_offer(&mut pane, document.settings());
        change(&mut pane);
        let reply = Ok(Catalog::Repository(repository("Orbit/App")));
        assert!(pane.finish(&query, id, reply).is_none());
        assert!(pane.catalog(&query.key()).is_none());
    }
}
