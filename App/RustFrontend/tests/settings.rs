use gh_rust_frontend::settings::*;
use std::io::Write;
use std::process::{Command, Stdio};

const DEFAULTS: &[u8] = include_bytes!("fixtures/stock-defaults.json");
const DISCOVERY: &[u8] = include_bytes!("fixtures/stock-discovery.json");
const CONFIGURED: &[u8] = include_bytes!("fixtures/stock-configured.json");

#[test]
fn legacy_defaults_and_discovered_focus_are_read_without_configured_repositories() {
    let defaults = SettingsDocument::decode(DEFAULTS).unwrap();
    let settings = defaults.settings();
    assert!(settings.repositories.is_empty());
    assert_eq!(settings.category, Category::Authored);
    assert_eq!(settings.focus, None);
    assert_eq!(settings.open_destination, OpenDestination::Browser);
    assert_eq!(settings.pull_request_sort, PullRequestSort::Title);
    assert_eq!(
        settings.repository_sort,
        RepositorySort::ModifiedNewestFirst
    );
    assert_eq!(settings.polling_seconds, 60);
    assert!(!settings.hide_dock_icon && !settings.start_at_login);
    assert!(settings.automatically_check_for_updates);
    assert_eq!(
        settings.query_limits,
        QueryLimits {
            search: 10,
            review_threads: 10,
            review_comments: 5,
            check_contexts: 15,
        }
    );
    let mut legacy = SettingsDocument::decode(DISCOVERY).unwrap();
    assert_eq!(legacy.settings().category, Category::ReviewRequested);
    assert!(legacy.settings().repositories.is_empty());
    assert_eq!(
        legacy.settings().focus.as_deref(),
        Some("example/discovered")
    );
    assert_eq!(
        legacy.settings().pull_request_sort,
        PullRequestSort::CreatedOldestFirst
    );
    assert_eq!(
        legacy.settings().repository_sort,
        RepositorySort::TeamDescending
    );
    assert_eq!(legacy.settings().open_destination, OpenDestination::Browser);
    assert!(legacy.apply(SettingsChange::OpenDestination(OpenDestination::InApp)));
    let encoded = legacy.encode();
    assert!(
        str::from_utf8(&encoded)
            .unwrap()
            .contains(r#""dashboardPullRequestScope":"reviewRequested""#)
    );
    assert_eq!(
        SettingsDocument::decode(&encoded).unwrap().settings(),
        legacy.settings()
    );
}

#[test]
fn configured_stock_settings_normalize_and_keep_opaque_values_after_candidate_edits() {
    let mut document = SettingsDocument::decode(CONFIGURED).unwrap();
    let settings = document.settings();
    assert_eq!(
        settings
            .repositories
            .iter()
            .map(Repository::full_name)
            .collect::<Vec<_>>(),
        ["Example/App", "Example/Tools"]
    );
    assert_eq!(settings.polling_seconds, 900);
    assert_eq!(settings.open_destination, OpenDestination::InApp);
    assert_eq!(
        settings.query_limits,
        QueryLimits {
            search: 1,
            review_threads: 100,
            review_comments: 20,
            check_contexts: 1,
        }
    );
    let [rule] = settings.notification_rules.as_slice() else {
        panic!("expected first observed rule")
    };
    assert!(rule.enabled);
    assert_eq!(rule.repository_id, "example/app");
    assert_eq!(rule.triggers, NotificationTrigger::ALL.into());
    assert_eq!(rule.workflows, ["ci", "release"]);
    assert_eq!(rule.jobs_by_workflow["ci"], ["build", "unit tests"]);
    assert!(!rule.jobs_by_workflow.contains_key("release"));
    assert!(document.apply(SettingsChange::HideDockIcon(false)));
    assert!(document.apply(SettingsChange::QueryLimit(QueryLimit::CheckContexts, 37)));
    let encoded = document.encode();
    let output = str::from_utf8(&encoded).unwrap();
    assert!(output.contains(r#""GitHubBackend":"in-process""#));
    assert!(output.contains(r#""futureChartOption":{"line":"🧪"}"#));
    assert!(output.contains(r#""selection":["🧪",true,null,184467440737095516160,-3.50e+004]"#));
    assert!(output.contains(r#""name":"future \"settings\" \\ directory""#));
    let decoded = SettingsDocument::decode(&encoded).unwrap();
    assert_eq!(decoded.settings(), document.settings());
    assert_eq!(decoded.encode(), encoded);
}

#[test]
fn removing_and_readding_a_repository_does_not_restore_retired_or_orphaned_rules() {
    let mut document = SettingsDocument::decode(CONFIGURED).unwrap();
    assert!(document.apply(SettingsChange::Focus(Repository::parse("Example/App"))));
    let keep = Repository::parse("example/tools").unwrap();
    assert!(document.apply(SettingsChange::Repositories(vec![keep.clone()])));
    assert!(document.settings().notification_rules.is_empty());
    assert!(document.settings().focus.is_none());
    let mut document = SettingsDocument::decode(&document.encode()).unwrap();
    assert!(document.apply(SettingsChange::Repositories(vec![
        keep,
        Repository::parse("Example/App").unwrap(),
        Repository::parse("outside/repo").unwrap(),
    ])));
    assert!(document.settings().notification_rules.is_empty());
    let encoded = String::from_utf8(document.encode()).unwrap();
    assert!(encoded.contains(r#""futureChartOption":{"line":"🧪"}"#));
}

#[test]
fn unreadable_settings_are_errors_and_integral_stock_values_are_exact() {
    for input in [
        b"[]".as_slice(),
        b"{} extra",
        b"{\"x\":[1,]}",
        b"{\"x\":\"\\ud800\"}",
        b"{\"x\":01}",
        &[0xff],
    ] {
        assert!(matches!(
            SettingsDocument::decode(input),
            Err(SettingsError::InvalidDocument)
        ));
    }
    for value in [
        "true",
        "3.01",
        "9223372036854775808",
        "9.223372036854775808e18",
    ] {
        let input = format!(r#"{{"pollingIntervalSeconds":{value}}}"#);
        assert!(matches!(
            SettingsDocument::decode(input.as_bytes()),
            Err(SettingsError::InvalidField("pollingIntervalSeconds"))
        ));
    }
    let input =
        br#"{"pollingIntervalSeconds":6.0e1,"graphQLSearchResultLimit":-9.223372036854775808e18}"#;
    let document = SettingsDocument::decode(input).unwrap();
    assert_eq!(document.settings().polling_seconds, 60);
    assert_eq!(document.settings().query_limits.search, 1);
}

#[test]
#[ignore = "requires GH_STOCK_SETTINGS_ORACLE built from the 0.7.0 tag"]
fn round_trip_with_stock_swift_codec() {
    let oracle = |input: &[u8], mode: &str| {
        let mut process = Command::new(std::env::var_os("GH_STOCK_SETTINGS_ORACLE").unwrap())
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        process.stdin.take().unwrap().write_all(input).unwrap();
        let result = process.wait_with_output().unwrap();
        assert!(result.status.success(), "stock settings oracle failed");
        result.stdout
    };
    for fixture in [DEFAULTS, DISCOVERY, CONFIGURED] {
        let stock_input = oracle(fixture, "canonicalize");
        let mut document = SettingsDocument::decode(&stock_input).unwrap();
        assert_eq!(
            document.settings(),
            SettingsDocument::decode(fixture).unwrap().settings()
        );
        assert_eq!(oracle(&document.encode(), "canonicalize"), stock_input);
        if fixture == CONFIGURED {
            assert!(document.apply(SettingsChange::HideDockIcon(false)));
            assert!(document.apply(SettingsChange::QueryLimit(QueryLimit::CheckContexts, 37)));
            let stock_output = oracle(&document.encode(), "verify-edited");
            assert_eq!(
                SettingsDocument::decode(&stock_output).unwrap().settings(),
                document.settings()
            );
        }
    }
}
