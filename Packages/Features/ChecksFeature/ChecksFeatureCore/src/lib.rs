#![forbid(unsafe_code)]

use gh_models::{
    checks::CheckEntry,
    dashboard::{
        BackendFailure, CheckDetails, CheckState, DashboardReference, PullRequestAddress, RequestId,
    },
};

pub fn status_text(check: &CheckEntry) -> String {
    match check.elapsed_seconds() {
        Some(seconds) if seconds >= 60 => {
            format!(
                "{} · {}m {}s",
                check.status.label(),
                seconds / 60,
                seconds % 60
            )
        }
        Some(seconds) => format!("{} · {seconds}s", check.status.label()),
        None => check.status.label().into(),
    }
}

#[derive(Default)]
pub struct Checks {
    selected: Option<PullRequestAddress>,
    target: Option<DashboardReference>,
    pending: Option<RequestId>,
    state: CheckState,
}

impl Checks {
    pub fn selected(&self) -> Option<&PullRequestAddress> {
        self.selected.as_ref()
    }

    pub fn expanded(&self) -> Option<(&PullRequestAddress, &CheckState)> {
        self.selected().map(|address| (address, &self.state))
    }

    pub fn toggle(&mut self, address: PullRequestAddress) {
        self.selected = (self.selected() != Some(&address)).then_some(address);
    }

    pub fn invalidate(&mut self) -> Option<RequestId> {
        self.target = None;
        self.pending.take()
    }

    pub fn unavailable(&mut self) -> Option<RequestId> {
        self.state = CheckState::Unavailable;
        self.invalidate()
    }

    pub fn stale(&mut self, error: BackendFailure) -> Option<RequestId> {
        let last_good = match std::mem::take(&mut self.state) {
            CheckState::Ready(details) => Some(details),
            CheckState::Stale { last_good, .. } => last_good,
            _ => None,
        };
        self.state = CheckState::Stale { last_good, error };
        self.invalidate()
    }

    /// Reconcile the current reference before the host considers issuing a scoped read.
    pub fn reconcile(
        &mut self,
        reference: Option<DashboardReference>,
        visible: bool,
    ) -> Option<RequestId> {
        if reference != self.target || (!visible && self.pending.is_some()) {
            self.unavailable()
        } else {
            None
        }
    }

    pub fn needs_read(&self, reference: DashboardReference) -> bool {
        self.target != Some(reference)
    }

    pub fn begin(&mut self, reference: DashboardReference, id: RequestId) {
        self.target = Some(reference);
        self.pending = Some(id);
        self.state = CheckState::Loading;
    }

    pub fn finish(&mut self, id: RequestId, result: Result<CheckDetails, BackendFailure>) {
        if self.pending != Some(id) {
            return;
        }
        self.pending = None;
        self.state = match result {
            Err(BackendFailure::StaleReference) => CheckState::Stale {
                last_good: None,
                error: BackendFailure::StaleReference,
            },
            // Allow an explicit collapse/reopen or a changed revision to retry.
            Err(BackendFailure::Cancelled) => CheckState::Unavailable,
            Err(error) => CheckState::Failed(error),
            Ok(details) => CheckState::Ready(details),
        };
    }
}
