#![forbid(unsafe_code)]

use gh_models::dashboard::{Authority, BackendFailure};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendStatus {
    Starting,
    NotConfigured,
    SignedOut,
    Authorizing {
        user_code: String,
        verification_url: String,
    },
    Ready(Authority),
    Reconnecting(Authority),
    Failed(BackendFailure),
}

impl BackendStatus {
    pub fn authority(&self) -> Option<Authority> {
        match self {
            Self::Ready(authority) | Self::Reconnecting(authority) => Some(*authority),
            _ => None,
        }
    }
}

/// The credential behind the session. The native host owns the choice and reports it here.
/// Only an OAuth session can ask an organization to approve the GHOrchestrator OAuth app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CredentialSource {
    #[default]
    OAuth,
    GitHubCli,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitHubCliFailure {
    Missing,
    LoggedOut,
    Outdated,
    TimedOut,
    Unusable,
    Rejected,
    Unverified,
}

impl GitHubCliFailure {
    /// Decode the native host's typed failure. An unknown value stays actionable.
    pub fn parse(value: &str) -> Self {
        match value {
            "missing" => Self::Missing,
            "loggedOut" => Self::LoggedOut,
            "outdated" => Self::Outdated,
            "timedOut" => Self::TimedOut,
            "rejected" => Self::Rejected,
            "unverified" => Self::Unverified,
            _ => Self::Unusable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitHubCliStatus {
    Checking,
    Available,
    Connecting,
    Failed(GitHubCliFailure),
}

/// How this build and this Mac can sign in to GitHub.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountAccess {
    pub source: CredentialSource,
    /// `None` until the first check.
    pub cli: Option<GitHubCliStatus>,
    pub oauth_configured: bool,
}

impl AccountAccess {
    pub fn uses_cli(&self) -> bool {
        self.source == CredentialSource::GitHubCli
    }
}

/// User intents from the shared account panel, executed by the host.
#[derive(Clone)]
pub enum AccountAction {
    SignIn,
    CancelSignIn,
    SignOut,
    Reconnect,
    UseGitHubCli,
    CheckGitHubCli,
    CopyCode(String),
    OpenVerificationPage(String),
}

#[cfg(test)]
mod tests {
    use super::GitHubCliFailure as Failure;

    #[test]
    fn every_native_failure_keeps_its_own_state() {
        // The raw values of `GitHubCLI.Failure` in the native host.
        for (value, failure) in [
            ("missing", Failure::Missing),
            ("loggedOut", Failure::LoggedOut),
            ("outdated", Failure::Outdated),
            ("timedOut", Failure::TimedOut),
            ("unusable", Failure::Unusable),
            ("rejected", Failure::Rejected),
            ("unverified", Failure::Unverified),
            ("a later release", Failure::Unusable),
        ] {
            assert_eq!(Failure::parse(value), failure);
        }
    }
}
