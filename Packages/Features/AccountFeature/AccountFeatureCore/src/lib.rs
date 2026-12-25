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

/// User intents from the shared account panel, executed by the host.
#[derive(Clone)]
pub enum AccountAction {
    SignIn,
    CancelSignIn,
    SignOut,
    Reconnect,
    CopyCode(String),
    OpenVerificationPage(String),
}
