//! A single reducer owns presentation state and dispatches scoped effects.
//! The caller delivers events serially and dispatches returned effects in order.

use crate::{
    dashboard::{
        Authority, BackendFailure, CheckDetails, CheckState, DashboardReference, DashboardRow,
        DashboardScope, DashboardSnapshot, DashboardStatus, FeedId, PullRequestAddress,
        RepositorySection, RequestId,
    },
    settings::{
        OpenDestination, Repository, SETTINGS_PATH, Settings, SettingsChange, SettingsDocument,
    },
};
use checks_feature_core::Checks;
use dashboard_feature_core::DashboardState;

pub use account_feature_core::BackendStatus;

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

struct Feed {
    scope: DashboardScope,
    last_sequence: Option<u64>,
}

#[derive(Default)]
struct SettingsWrite {
    pending: Option<RequestId>,
    dirty: bool,
    error: Option<String>,
}

pub struct Frontend {
    settings: SettingsDocument,
    write: SettingsWrite,
    next_id: u64,
    backend: BackendStatus,
    feed: Option<Feed>,
    refresh: Option<(RequestId, Option<u64>)>,
    dashboard: DashboardState,
    dashboard_visible: bool,
    utility_windows_visible: usize,
    checks: Checks,
}

impl Frontend {
    pub fn new(settings: SettingsDocument) -> Self {
        Self {
            settings,
            write: SettingsWrite::default(),
            next_id: 0,
            backend: BackendStatus::Starting,
            feed: None,
            refresh: None,
            dashboard: DashboardState::default(),
            dashboard_visible: false,
            utility_windows_visible: 0,
            checks: Checks::default(),
        }
    }

    pub fn settings(&self) -> &Settings {
        self.settings.settings()
    }

    pub fn settings_error(&self) -> Option<&str> {
        self.write.error.as_deref()
    }

    pub fn settings_pending(&self) -> bool {
        self.write.dirty || self.write.pending.is_some()
    }

    pub fn backend_status(&self) -> &BackendStatus {
        &self.backend
    }

    pub fn dashboard_status(&self) -> &DashboardStatus {
        self.dashboard.status()
    }

    /// True for a usable snapshot, including an authoritative empty snapshot.
    pub fn has_snapshot(&self) -> bool {
        self.dashboard.has_snapshot()
    }

    pub fn dashboard(&self) -> &DashboardState {
        &self.dashboard
    }

    pub fn visible_rows(&self) -> Vec<&DashboardRow> {
        self.dashboard.visible_rows(self.settings())
    }

    pub fn visible_sections(&self) -> Vec<RepositorySection<'_>> {
        self.dashboard.visible_sections(self.settings())
    }

    pub fn visible_sections_with(
        &self,
        compare_names: impl Fn(&str, &str) -> std::cmp::Ordering + Copy,
    ) -> Vec<RepositorySection<'_>> {
        self.dashboard
            .visible_sections_with(self.settings(), compare_names)
    }

    fn filtered_rows(&self) -> impl Iterator<Item = &DashboardRow> {
        self.dashboard.filtered_rows(self.settings())
    }

    pub fn available_repositories(&self) -> Vec<Repository> {
        self.dashboard.available_repositories(self.settings())
    }

    pub fn expanded_checks(&self) -> Option<(&PullRequestAddress, &CheckState)> {
        if !self.dashboard_visible {
            return None;
        }
        self.checks.expanded()
    }

    pub fn dock_visible(&self) -> bool {
        !self.settings().hide_dock_icon || self.utility_windows_visible != 0
    }

    pub fn dispatch(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::BackendChanged(status) => self.backend_changed(status, &mut effects),
            Event::DashboardUpdate {
                scope,
                sequence,
                snapshot,
            } => {
                self.dashboard_update(scope, sequence, snapshot, &mut effects);
            }
            Event::DashboardEnded { scope, failure } => {
                if self.feed.as_ref().is_some_and(|feed| feed.scope == scope) {
                    self.stop_feed(&mut effects);
                    self.dashboard.set_status(DashboardStatus::Failed(failure));
                }
            }
            Event::Refresh => self.refresh(&mut effects),
            Event::RefreshFinished { id, result } => {
                if let Some((pending, sequence)) = self.refresh
                    && pending == id
                {
                    self.refresh = None;
                    let current_sequence = self.feed.as_ref().and_then(|feed| feed.last_sequence);
                    if let Err(failure) = result
                        && failure != BackendFailure::Cancelled
                        && (sequence == current_sequence
                            || *self.dashboard.status() == DashboardStatus::Loading)
                    {
                        self.dashboard.set_status(DashboardStatus::Failed(failure));
                    }
                }
            }
            Event::ChangeSettings(change) => self.change_settings(change, &mut effects),
            Event::SettingsSaved { id, result } => self.settings_saved(id, result, &mut effects),
            Event::RetrySave => self.save(&mut effects),
            Event::DashboardVisibility(visible) => {
                self.dashboard_visible = visible;
                self.reconcile_checks(&mut effects);
            }
            Event::UtilityWindowsVisible(count) => {
                let previous = self.dock_visible();
                self.utility_windows_visible = count;
                self.update_dock(previous, &mut effects);
            }
            Event::ToggleChecks(address) => {
                if self.dashboard_visible && self.filtered_rows().any(|row| row.address == address)
                {
                    self.checks.toggle(address);
                    self.reconcile_checks(&mut effects);
                }
            }
            Event::ChecksFinished { id, result } => {
                self.checks.finish(id, result);
            }
            Event::OpenSettings => {
                if self.dashboard_visible {
                    self.dashboard_visible = false;
                    self.reconcile_checks(&mut effects);
                    effects.push(Effect::DismissDashboard);
                }
                effects.push(Effect::ShowSettings);
            }
            Event::OpenPullRequest(address) => {
                effects.extend(self.pull_request_route(&address, None));
            }
            Event::OpenReviewComments {
                address,
                thread_url,
            } => {
                effects.extend(self.pull_request_route(&address, thread_url));
            }
            Event::OpenGitHub(url) => effects.push(Effect::OpenBrowser(url)),
            Event::NotificationClicked(url) => {
                effects.extend(notification_route(self.settings().open_destination, url));
            }
        }
        effects
    }

    fn pull_request_route(
        &self,
        address: &PullRequestAddress,
        thread_url: Option<String>,
    ) -> Option<Effect> {
        let row = self.filtered_rows().find(|row| &row.address == address)?;
        let original_url = thread_url.unwrap_or_else(|| row.url.clone());
        Some(match self.settings().open_destination {
            OpenDestination::Browser => Effect::OpenBrowser(original_url),
            OpenDestination::InApp => Effect::OpenViewer {
                address: row.address.clone(),
                original_url,
            },
        })
    }

    fn next_id(&mut self) -> u64 {
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("frontend effect identity exhausted");
        self.next_id
    }

    fn backend_changed(&mut self, status: BackendStatus, effects: &mut Vec<Effect>) {
        if self.backend == status {
            return;
        }
        if self.backend.authority() != status.authority() {
            self.stop_feed(effects);
            self.dashboard.clear();
            self.checks = Checks::default();
        }
        self.backend = status;
        if let BackendStatus::Ready(authority) = self.backend {
            if self.feed.is_none() {
                self.start_feed(authority, effects);
            } else {
                self.reconcile_checks(effects);
            }
        }
    }

    fn start_feed(&mut self, authority: Authority, effects: &mut Vec<Effect>) {
        let scope = DashboardScope {
            authority,
            feed: FeedId(self.next_id()),
            category: self.settings().category,
        };
        self.feed = Some(Feed {
            scope,
            last_sequence: None,
        });
        self.dashboard.begin_loading();
        effects.push(Effect::WatchDashboard {
            scope,
            search_limit: self.settings().query_limits.search,
            polling_seconds: self.settings().polling_seconds,
        });
    }

    fn stop_feed(&mut self, effects: &mut Vec<Effect>) {
        effects.extend(self.checks.unavailable().map(Effect::Cancel));
        if let Some((id, _)) = self.refresh.take() {
            effects.push(Effect::Cancel(id));
        }
        if let Some(feed) = self.feed.take() {
            effects.push(Effect::StopDashboard(feed.scope));
        }
        self.dashboard.retire_references();
    }

    fn refresh(&mut self, effects: &mut Vec<Effect>) {
        let BackendStatus::Ready(authority) = self.backend else {
            return;
        };
        match &self.feed {
            None => self.start_feed(authority, effects),
            Some(feed) if self.refresh.is_none() => {
                let scope = feed.scope;
                let sequence = feed.last_sequence;
                let id = RequestId(self.next_id());
                self.refresh = Some((id, sequence));
                effects.push(Effect::RefreshDashboard { id, scope });
            }
            Some(_) => {}
        }
    }

    fn dashboard_update(
        &mut self,
        scope: DashboardScope,
        sequence: u64,
        snapshot: DashboardSnapshot,
        effects: &mut Vec<Effect>,
    ) {
        let Some(feed) = self.feed.as_mut() else {
            return;
        };
        if feed.scope != scope || feed.last_sequence.is_some_and(|last| sequence <= last) {
            return;
        }
        feed.last_sequence = Some(sequence);
        let status = match snapshot {
            DashboardSnapshot::Loading { last_good } => {
                self.dashboard.seed_last_good(last_good);
                self.dashboard.begin_loading();
                DashboardStatus::Loading
            }
            DashboardSnapshot::Stale { last_good, failure } => {
                self.dashboard.seed_last_good(last_good);
                if failure == BackendFailure::Cancelled {
                    self.dashboard.status_after_cancel()
                } else {
                    if self.checks.selected().is_some() {
                        effects.extend(self.checks.stale(failure.clone()).map(Effect::Cancel));
                    }
                    DashboardStatus::Failed(failure)
                }
            }
            DashboardSnapshot::Ready { rows, warnings } => {
                self.dashboard.set_rows(rows);
                self.reconcile_checks(effects);
                DashboardStatus::Fresh { warnings }
            }
        };
        self.dashboard.set_status(status);
    }

    fn reconcile_checks(&mut self, effects: &mut Vec<Effect>) {
        let row = self
            .checks
            .selected()
            .and_then(|address| self.filtered_rows().find(|row| row.address == *address));
        let Some(row) = row else {
            effects.extend(self.checks.invalidate().map(Effect::Cancel));
            self.checks = Checks::default();
            return;
        };
        let reference = row.reference;
        effects.extend(
            self.checks
                .reconcile(reference, self.dashboard_visible)
                .map(Effect::Cancel),
        );
        if !self.dashboard_visible {
            return;
        }
        let Some(reference) = reference else {
            effects.extend(self.checks.unavailable().map(Effect::Cancel));
            return;
        };
        if !self.checks.needs_read(reference) {
            return;
        }
        let (Some(feed), BackendStatus::Ready(_)) = (&self.feed, &self.backend) else {
            effects.extend(self.checks.unavailable().map(Effect::Cancel));
            return;
        };
        let scope = feed.scope;
        let id = RequestId(self.next_id());
        self.checks.begin(reference, id);
        effects.push(Effect::ReadChecks {
            id,
            scope,
            reference,
            check_limit: self.settings().query_limits.check_contexts,
        });
    }

    fn change_settings(&mut self, change: SettingsChange, effects: &mut Vec<Effect>) {
        let previous = self.settings().clone();
        let dock_visible = self.dock_visible();
        if !self.settings.apply(change) {
            return;
        }
        let current = self.settings();
        let category_changed = current.category != previous.category;
        let feed_changed = category_changed
            || current.polling_seconds != previous.polling_seconds
            || current.query_limits.search != previous.query_limits.search;
        let check_limit_changed =
            current.query_limits.check_contexts != previous.query_limits.check_contexts;
        if feed_changed {
            self.stop_feed(effects);
            if category_changed {
                self.dashboard.clear();
                self.checks = Checks::default();
            }
            if let BackendStatus::Ready(authority) = self.backend {
                self.start_feed(authority, effects);
            }
        } else if check_limit_changed {
            effects.extend(self.checks.invalidate().map(Effect::Cancel));
        }
        self.reconcile_checks(effects);
        self.update_dock(dock_visible, effects);
        self.write.dirty = true;
        self.save(effects);
    }

    fn update_dock(&self, previous: bool, effects: &mut Vec<Effect>) {
        let current = self.dock_visible();
        if current != previous {
            effects.push(Effect::SetDockVisible(current));
        }
    }

    fn save(&mut self, effects: &mut Vec<Effect>) {
        if !self.write.dirty || self.write.pending.is_some() {
            return;
        }
        let id = RequestId(self.next_id());
        self.write.pending = Some(id);
        self.write.dirty = false;
        self.write.error = None;
        effects.push(Effect::SaveSettings {
            id,
            relative_path: SETTINGS_PATH,
            json: self.settings.encode(),
        });
    }

    fn settings_saved(
        &mut self,
        id: RequestId,
        result: Result<(), String>,
        effects: &mut Vec<Effect>,
    ) {
        if self.write.pending != Some(id) {
            return;
        }
        self.write.pending = None;
        match result {
            Ok(()) => self.save(effects),
            Err(error) => {
                self.write.dirty = true;
                self.write.error = Some(error);
            }
        }
    }
}

/// Keep the system notification's original URL even when no dashboard has loaded.
fn notification_route(destination: OpenDestination, url: String) -> Option<Effect> {
    let (scheme, _) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    if destination == OpenDestination::InApp
        && let Some(link) = crate::viewer::Link::parse(&url)
    {
        return Some(Effect::OpenViewer {
            address: link.address,
            original_url: url,
        });
    }
    Some(Effect::OpenBrowser(url))
}
