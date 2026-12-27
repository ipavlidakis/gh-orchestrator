use crate::{
    dashboard::{
        BackendFailure, CheckDetails, DashboardReference, DashboardScope, DashboardSnapshot,
        PullRequestAddress, RequestId,
    },
    settings::SettingsChange,
};
use account_feature_core::BackendStatus;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Configure and subscribe to the global category. The backend owns cadence.
    WatchDashboard {
        scope: DashboardScope,
        search_limit: u8,
        polling_seconds: u16,
    },
    StopDashboard(DashboardScope),
    RefreshDashboard {
        id: RequestId,
        scope: DashboardScope,
    },
    ReadChecks {
        id: RequestId,
        scope: DashboardScope,
        reference: DashboardReference,
        check_limit: u8,
    },
    Cancel(RequestId),
    SaveSettings {
        id: RequestId,
        relative_path: &'static str,
        json: Vec<u8>,
    },
    OpenBrowser(String),
    OpenViewer {
        address: PullRequestAddress,
        original_url: String,
    },
    DismissDashboard,
    ShowSettings,
    SetDockVisible(bool),
}

#[derive(Debug)]
pub enum Event {
    BackendChanged(BackendStatus),
    DashboardUpdate {
        scope: DashboardScope,
        /// Strictly increasing for one feed, after native replay/deduplication.
        sequence: u64,
        snapshot: DashboardSnapshot,
        /// Unix milliseconds for the last successful listing in this snapshot.
        refreshed_at_ms: Option<i64>,
    },
    DashboardEnded {
        scope: DashboardScope,
        failure: BackendFailure,
    },
    Refresh,
    RefreshFinished {
        id: RequestId,
        result: Result<(), BackendFailure>,
    },
    ChangeSettings(SettingsChange),
    SettingsSaved {
        id: RequestId,
        result: Result<(), String>,
    },
    RetrySave,
    DashboardVisibility(bool),
    /// Count of actual visible Settings and viewer windows.
    UtilityWindowsVisible(usize),
    ToggleChecks(PullRequestAddress),
    ChecksFinished {
        id: RequestId,
        result: Result<CheckDetails, BackendFailure>,
    },
    OpenSettings,
    OpenPullRequest(PullRequestAddress),
    /// Open Conversation or an exact permalink already available to the caller.
    OpenReviewComments {
        address: PullRequestAddress,
        thread_url: Option<String>,
    },
    /// An explicit GitHub action, carrying an exact trusted destination.
    OpenGitHub(String),
    NotificationClicked(String),
}
