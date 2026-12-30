#![forbid(unsafe_code)]

//! Frontend backend transport and codecs for the versioned app-local messages.

pub mod dashboard;
pub mod public_pictures;
pub mod public_releases;
pub mod settings;
pub mod support;
pub mod viewer;

const fn refresh_key(mac: bool) -> &'static str {
    if mac { "Command-R" } else { "Ctrl+R" }
}

/// The key that reloads a pull request, as a message names it.
pub const REFRESH_KEY: &str = refresh_key(cfg!(target_os = "macos"));

/// The messages for a person are written with the key of the Mac.
fn with_refresh_key(message: &str, mac: bool) -> String {
    message.replace(refresh_key(true), refresh_key(mac))
}

use gh_models::dashboard::{Authority, BackendFailure, PullRequestAddress};
use gh_settings::Category;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

/// Binding requested from the trusted backend. Each open binding owns its references.
pub enum Scope {
    Dashboard(Category),
    Diagnostics,
    /// The notices of the configured rules. Where the app's own host delivers them.
    Notifications,
    Repositories,
    PullRequest(PullRequestAddress),
}

impl Scope {
    pub fn wire(&self) -> Value {
        match self {
            Self::Dashboard(category) => json!({"dashboard": {"_0": category_tag(*category)}}),
            Self::Diagnostics => json!({"diagnostics": {}}),
            Self::Notifications => json!({"notifications": {}}),
            Self::Repositories => json!({"repositories": {}}),
            Self::PullRequest(address) => json!({"pullRequest": {"_0": viewer::address(address)}}),
        }
    }
}

pub fn category_tag(category: Category) -> &'static str {
    match category {
        Category::Authored => "authored",
        Category::ReviewRequested => "reviewRequested",
        Category::AllOpen => "observed",
    }
}

/// A binding issued by the backend on this connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ScopeId(pub u64);

impl ScopeId {
    pub const ROOT: Self = Self(0);
}

/// An accepted request, for cancellation and correlation on this connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket(pub u64);

pub enum Message {
    Success(Success),
    Failure(BackendFailure),
}

#[derive(Deserialize)]
pub struct Success {
    pub authority: Option<Uuid>,
    pub reply: Value,
}

pub type Completion = Box<dyn Fn(Ticket, Message, Option<Value>)>;

/// Asynchronous access to the trusted, scoped backend. A rejected submission
/// returns `None` and never invokes its completion. An accepted submission
/// assigns a ticket before delivering its single terminal reply on the caller's
/// event thread. Failures may carry operation-specific wire details.
pub trait Backend {
    fn open(&self, scope: Scope) -> Option<ScopeId>;
    fn submit(
        &mut self,
        scope: ScopeId,
        authority: Option<Authority>,
        command: Value,
        completion: Completion,
    ) -> Option<Ticket>;
    fn cancel(&self, ticket: Ticket);
    fn close(&self, scope: ScopeId);
    fn shutdown(&self);
}
