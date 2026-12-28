#[path = "journeys/dashboard.rs"]
mod dashboard;
#[path = "journeys/settings.rs"]
mod settings;

use platform_composition_core::{dashboard::*, frontend::*, settings::*};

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
        tally: None,
        comments: 0,
        labels: Vec::new(),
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
        refreshed_at_ms: Some(sequence as i64 * 1_000),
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
        refreshed_at_ms: None,
        snapshot: DashboardSnapshot::Stale {
            last_good: vec![],
            failure,
        },
    }
}
