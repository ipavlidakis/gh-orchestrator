use gh_models::dashboard::BackendFailure;
use serde_json::Value;
use std::fmt;
use uuid::Uuid;

#[derive(Clone)]
pub enum ViewedEvent {
    Ignored,
    Admitted,
    HelperAccepted,
    HelperUnavailable,
    PreflightStale,
    Rejected(Option<Stage>, Cause),
    Unconfirmed(Option<Cause>),
    ReceiptMismatch,
    Acknowledged,
    Checking,
    RetryingCheck,
    CheckUnavailable,
    CheckFailed(Cause),
    CheckMatched,
    CheckUnchanged,
}

#[derive(Clone, Copy)]
pub enum Stage {
    Preflight,
    Mutation,
}

/// GitHub's GraphQL rejection, reduced to values that are safe to export.
#[derive(Clone)]
pub struct GraphQlRejection {
    reason: GraphQlReason,
    code: Option<&'static str>,
    request_id: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum GraphQlReason {
    Denied,
    OAuthAppRestricted,
    SamlRequired,
    IpNotAllowed,
    TargetUnavailable,
    Rejected,
}

#[derive(Clone)]
pub enum Cause {
    AccessDenied,
    StaleReference,
    AuthenticationRequired,
    Capacity,
    Cancelled,
    RateLimited,
    Transport,
    InvalidResponse,
    ResponseTooLarge,
    MissingReceipt,
    GraphQl(GraphQlRejection),
    GraphQlRejected,
    HttpStatus(u16),
    BackendFailure,
}

impl GraphQlRejection {
    fn new(value: &Value) -> Option<Self> {
        let reason = match value["reason"].as_str()? {
            "oauthAppRestricted" => GraphQlReason::OAuthAppRestricted,
            "samlRequired" => GraphQlReason::SamlRequired,
            "ipNotAllowed" => GraphQlReason::IpNotAllowed,
            "targetUnavailable" => GraphQlReason::TargetUnavailable,
            "rejected" => GraphQlReason::Rejected,
            _ => GraphQlReason::Denied,
        };
        let code = match value["code"].as_str() {
            Some("forbidden") => Some("FORBIDDEN"),
            Some("unauthorized") => Some("UNAUTHORIZED"),
            Some("insufficientScopes") => Some("INSUFFICIENT_SCOPES"),
            Some("notFound") => Some("NOT_FOUND"),
            Some("unprocessable") => Some("UNPROCESSABLE"),
            _ => None,
        };
        let request_id = value["requestID"]
            .as_str()
            .filter(|id| {
                (1..=64).contains(&id.len())
                    && id
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() || byte == b':')
            })
            .map(str::to_owned);
        Some(Self {
            reason,
            code,
            request_id,
        })
    }
}

/// What the user can do about a rejected Viewed change. The viewer names the
/// organization itself when it has not approved the OAuth app.
pub(crate) fn viewed_rejection_message(value: &Value) -> Option<&'static str> {
    let stage = stage(&value["stage"])?;
    Some(match GraphQlRejection::new(value)?.reason {
        GraphQlReason::Denied | GraphQlReason::OAuthAppRestricted => {
            "GitHub denied access while changing Viewed. Check your GitHub session and repository permissions."
        }
        GraphQlReason::SamlRequired => {
            "This organization requires SAML single sign-on. Sign in to the organization on GitHub, then sign out of GHOrchestrator and sign in again."
        }
        GraphQlReason::IpNotAllowed => {
            "This organization’s IP allow list blocked the change. Connect to an allowed network or VPN and try again."
        }
        GraphQlReason::TargetUnavailable => {
            "GitHub could not find this pull request or file. Check your repository access and refresh the pull request."
        }
        GraphQlReason::Rejected => match stage {
            Stage::Preflight => {
                "GitHub could not verify the current diff. Refresh the pull request before changing Viewed."
            }
            Stage::Mutation => {
                "GitHub rejected the Viewed change. Refresh the pull request and try again."
            }
        },
    })
}

impl ViewedEvent {
    /// The organization that owns the repository has not approved this OAuth app.
    pub fn needs_oauth_approval(&self) -> bool {
        matches!(self, Self::Rejected(_, Cause::GraphQl(rejection))
            if rejection.reason == GraphQlReason::OAuthAppRestricted)
    }

    /// Replaces the rejection message when its advice differs for a GitHub CLI account.
    pub fn github_cli_message(&self) -> Option<&'static str> {
        matches!(self, Self::Rejected(_, Cause::GraphQl(rejection))
            if rejection.reason == GraphQlReason::SamlRequired)
        .then_some(
            "This organization requires SAML single sign-on. Run “gh auth refresh” in Terminal and authorize GitHub CLI for the organization, then choose Reconnect in Settings → GitHub.",
        )
    }

    /// Projects the signed helper's typed failure. Only finite tags and valid
    /// HTTP status codes cross into the event history.
    pub fn from_write_failure(value: &Value, id: Uuid) -> Option<Self> {
        let backend = value.pointer("/backend/_0")?;
        if let Some(uncertain) = backend.get("uncertain") {
            let receipt = uncertain["command"]
                .as_str()
                .and_then(|id| Uuid::parse_str(id).ok());
            if receipt != Some(id) {
                return Some(Self::ReceiptMismatch);
            }
            let context = &uncertain["viewedPost"];
            let cause = if context.get("transport").is_some() {
                Some(Cause::Transport)
            } else if context.get("responseTooLarge").is_some() {
                Some(Cause::ResponseTooLarge)
            } else if context.get("noReceipt").is_some() {
                Some(Cause::MissingReceipt)
            } else {
                context
                    .pointer("/httpStatus/_0")
                    .map(|status| http_status(status.as_u64()).unwrap_or(Cause::MissingReceipt))
            };
            return Some(Self::Unconfirmed(cause));
        }
        let viewer = &backend["viewer"]["_0"];
        if viewer.get("diffRevisionChanged").is_some() {
            return Some(Self::PreflightStale);
        }
        if let Some(graphql) = viewer.get("fileViewedGraphQL") {
            let cause = Cause::GraphQl(GraphQlRejection::new(graphql)?);
            return Some(Self::Rejected(Some(stage(&graphql["stage"])?), cause));
        }
        if let Some(github) = viewer.get("gitHub") {
            let failure = &github["_0"];
            let cause = if failure.get("transportUnavailable").is_some() {
                Cause::Transport
            } else if failure.get("invalidResponse").is_some() {
                Cause::InvalidResponse
            } else if failure.get("throttled").is_some() {
                Cause::RateLimited
            } else if failure.get("graphQLRejected").is_some() {
                Cause::GraphQlRejected
            } else if failure.get("missingSession").is_some() {
                Cause::AuthenticationRequired
            } else {
                http_status(failure.pointer("/httpStatus/_0").and_then(Value::as_u64))
                    .unwrap_or(Cause::BackendFailure)
            };
            return Some(Self::Rejected(stage(&github["viewedStage"]), cause));
        }
        let cause = if backend.get("denied").is_some() {
            Cause::AccessDenied
        } else if backend.get("signedOut").is_some() {
            Cause::AuthenticationRequired
        } else if ["expiredReference", "staleReference", "staleGeneration"]
            .iter()
            .any(|tag| backend.get(tag).is_some())
        {
            Cause::StaleReference
        } else if backend.get("throttled").is_some() {
            Cause::RateLimited
        } else if backend.get("capacityExceeded").is_some() {
            Cause::Capacity
        } else {
            return None;
        };
        Some(Self::Rejected(None, cause))
    }

    pub fn from_check_failure(failure: &BackendFailure) -> Self {
        let cause = match failure {
            BackendFailure::AuthenticationRequired => Cause::AuthenticationRequired,
            BackendFailure::AccessDenied => Cause::AccessDenied,
            BackendFailure::Cancelled => Cause::Cancelled,
            BackendFailure::StaleReference => Cause::StaleReference,
            BackendFailure::RateLimited { .. } => Cause::RateLimited,
            BackendFailure::Request { status, .. } => {
                http_status(status.map(u64::from)).unwrap_or(Cause::BackendFailure)
            }
            _ => Cause::BackendFailure,
        };
        Self::CheckFailed(cause)
    }
}

fn stage(field: &Value) -> Option<Stage> {
    match field.as_str()? {
        "preflight" => Some(Stage::Preflight),
        "mutation" => Some(Stage::Mutation),
        _ => None,
    }
}

fn http_status(status: Option<u64>) -> Option<Cause> {
    let status = status.filter(|status| (100..=599).contains(status))?;
    Some(Cause::HttpStatus(status as u16))
}

impl fmt::Display for ViewedEvent {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Ignored => "Viewer did not admit action",
            Self::Admitted => "Viewer admitted change",
            Self::HelperAccepted => "Change queued for signed helper",
            Self::HelperUnavailable => "Change could not be queued for signed helper",
            Self::PreflightStale => "Preflight blocked change | Stale file or diff revision",
            Self::Rejected(Some(Stage::Preflight), cause) => {
                return write!(out, "Preflight rejected | {cause}");
            }
            Self::Rejected(Some(Stage::Mutation), cause) => {
                return write!(out, "Mutation rejected after POST started | {cause}");
            }
            Self::Rejected(None, cause) => return write!(out, "Change rejected | {cause}"),
            Self::Unconfirmed(Some(cause)) => {
                return write!(out, "Outcome unconfirmed after POST started | {cause}");
            }
            Self::Unconfirmed(None) => "Outcome unconfirmed, POST start unknown",
            Self::ReceiptMismatch => "Outcome unconfirmed, receipt did not match action",
            Self::Acknowledged => "Signed helper confirmed matching mutation receipt",
            Self::Checking => "Checking Viewed status after unconfirmed change",
            Self::RetryingCheck => "Viewer admitted read-only retry of Viewed status",
            Self::CheckUnavailable => "Viewed confirmation read could not start",
            Self::CheckFailed(cause) => {
                return write!(out, "Viewed confirmation read failed | {cause}");
            }
            Self::CheckMatched => "Viewed confirmation read matched requested state",
            Self::CheckUnchanged => "Viewed confirmation read returned previous state",
        };
        out.write_str(label)
    }
}

impl fmt::Display for GraphQlRejection {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self.reason {
            GraphQlReason::Denied => "GraphQL access denied",
            GraphQlReason::OAuthAppRestricted => "GraphQL OAuth app access restricted",
            GraphQlReason::SamlRequired => "GraphQL SAML single sign-on required",
            GraphQlReason::IpNotAllowed => "GraphQL IP address not allowed",
            GraphQlReason::TargetUnavailable => "GraphQL target unavailable",
            GraphQlReason::Rejected => "GraphQL rejected",
        })?;
        if let Some(code) = self.code {
            write!(out, " | Code {code}")?;
        }
        if let Some(id) = &self.request_id {
            write!(out, " | GitHub request {id}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::AccessDenied => "Access denied",
            Self::StaleReference => "Stale reference",
            Self::AuthenticationRequired => "Authentication required",
            Self::Capacity => "Helper capacity exceeded",
            Self::Cancelled => "Cancelled",
            Self::RateLimited => "Rate limited",
            Self::Transport => "Transport failure",
            Self::InvalidResponse => "Invalid response",
            Self::ResponseTooLarge => "Response too large",
            Self::MissingReceipt => "No matching receipt",
            Self::GraphQl(rejection) => return rejection.fmt(out),
            Self::GraphQlRejected => "GraphQL rejected",
            Self::HttpStatus(status) => return write!(out, "HTTP {status}"),
            Self::BackendFailure => "Backend failure",
        };
        out.write_str(label)
    }
}
