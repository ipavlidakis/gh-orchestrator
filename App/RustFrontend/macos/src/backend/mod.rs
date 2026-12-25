mod dashboard;
mod diagnostics;
mod session;
mod settings;
mod viewer;

pub use dashboard::{
    cancel, checks, reconfigure_notifications, record_notification_settings, refresh, stop, watch,
};
pub use session::{cancel_sign_in, sign_in, sign_out, start};
pub use settings::notification_catalog;
pub use viewer::{
    ViewerScope, close_viewer, open_viewer, read_viewer, read_viewer_actions, write_viewer,
};

use crate::{notifications, platform};
use gh_backend::{Message, Scope, ScopeId, Ticket};
use gh_rust_frontend::dashboard::{Authority, BackendFailure, DashboardScope};
use gpui::App;
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

pub struct Backend {
    port: Box<dyn gh_backend::Backend>,
    configured: bool,
    auth: Option<(Ticket, Auth)>,
    reads: BTreeMap<u64, Ticket>,
    dashboard: Option<Feed>,
    applying_configuration: bool,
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
    Cancelling,
    SignOut,
}

impl Backend {
    pub fn new(port: Box<dyn gh_backend::Backend>, configured: bool) -> Self {
        Self {
            port,
            configured,
            auth: None,
            reads: BTreeMap::new(),
            dashboard: None,
            applying_configuration: false,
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
        completion: impl Fn(Ticket, Message, &mut App) + 'static,
    ) -> Option<Ticket> {
        self.submit_with_failure(scope, authority, command, move |id, message, _, cx| {
            completion(id, message, cx);
        })
    }

    fn submit_with_failure(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: impl Fn(Ticket, Message, Option<Value>, &mut App) + 'static,
    ) -> Option<Ticket> {
        self.port.submit(
            scope,
            authority,
            command,
            Box::new(move |id, message, failure| {
                platform::update(|cx| completion(id, message, failure, cx));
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
