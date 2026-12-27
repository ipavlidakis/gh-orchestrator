#![forbid(unsafe_code)]

use gh_models::dashboard::{Authority, BackendFailure};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackendStatus {
    Starting,
    SignedOut,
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

/// Why the account of the installed `gh` could not become the session.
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
