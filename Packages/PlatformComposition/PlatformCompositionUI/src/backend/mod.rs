mod dashboard;
mod diagnostics;
mod github_cli;
mod session;
mod settings;
mod viewer;

pub use dashboard::{
    cancel, checks, reconfigure_notifications, record_notification_settings, refresh, stop, watch,
};
pub use github_cli::{check_first, check_github_cli, connect_github_cli, reconnect};
pub use session::{cancel_sign_in, sign_in, sign_out, start};
pub use settings::notification_catalog;
pub use viewer::{
    ViewerScope, close_viewer, open_viewer, read_viewer, read_viewer_actions, write_viewer,
};

use crate::{Composition, CompositionState, notifications, platform};
use gh_backend::{Message, Scope, ScopeId, Ticket};
use gpui::App;
use platform_composition_core::dashboard::{Authority, BackendFailure, DashboardScope};
use serde_json::Value;
use std::collections::BTreeMap;
use std::{cell::RefCell, rc::Weak};
use uuid::Uuid;

pub struct Backend {
    composition: Weak<RefCell<CompositionState>>,
    port: Box<dyn gh_backend::Backend>,
    auth: Option<(Ticket, Auth)>,
    reads: BTreeMap<u64, Ticket>,
    dashboard: Option<Feed>,
    applying_configuration: bool,
    /// Set by the one automatic `gh` read after a rejected credential. A loaded dashboard clears it.
    reread_github_cli: bool,
    diagnostics: Option<ScopeId>,
    notifications: notifications::Schedule,
}

struct Feed {
    portable: DashboardScope,
    native: ScopeId,
    sequence: u64,
    dashboard_id: Uuid,
    configuration: Option<notifications::Configuration>,
    synchronizing: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Auth {
    Restore,
    SignIn,
    GitHubCli,
    Cancelling,
    SignOut,
}

impl Backend {
    pub fn new(
        composition: Weak<RefCell<CompositionState>>,
        port: Box<dyn gh_backend::Backend>,
    ) -> Self {
        Self {
            composition,
            port,
            auth: None,
            reads: BTreeMap::new(),
            dashboard: None,
            applying_configuration: false,
            reread_github_cli: false,
            diagnostics: None,
            notifications: notifications::Schedule::default(),
        }
    }

    fn open(&self, scope: Scope) -> Option<ScopeId> {
        self.port.open(scope)
    }

    fn submit(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: impl Fn(&Composition, Ticket, Message, &mut App) + 'static,
    ) -> Option<Ticket> {
        self.submit_with_failure(
            scope,
            authority,
            command,
            move |composition, id, message, _, cx| {
                completion(composition, id, message, cx);
            },
        )
    }

    fn submit_with_failure(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: impl Fn(&Composition, Ticket, Message, Option<Value>, &mut App) + 'static,
    ) -> Option<Ticket> {
        let composition = self.composition.clone();
        self.port.submit(
            scope,
            authority,
            command,
            Box::new(move |id, message, failure| {
                if let Some(composition) = composition.upgrade() {
                    platform::update(|cx| completion(&composition, id, message, failure, cx));
                }
            }),
        )
    }

    fn cancel(&self, ticket: Ticket) {
        self.port.cancel(ticket);
    }

    fn close(&self, scope: ScopeId) {
        self.port.close(scope);
    }

    pub fn shutdown(&self) {
        self.port.shutdown();
    }
}

fn malformed() -> BackendFailure {
    BackendFailure::Request {
        status: None,
        message: "The service returned unreadable data. Refresh to retry.".into(),
    }
}
