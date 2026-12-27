use gh_models::dashboard::BackendFailure;
use serde_json::Value;
use std::fmt;
use uuid::Uuid;

#[derive(Clone, Copy)]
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

#[derive(Clone, Copy)]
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
    GraphQlDenied,
    GraphQlTargetUnavailable,
    GraphQlRejected,
    HttpStatus(u16),
    BackendFailure,
}

impl ViewedEvent {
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
            let cause = match graphql["reason"].as_str()? {
                "accessDenied" => Cause::GraphQlDenied,
                "targetUnavailable" => Cause::GraphQlTargetUnavailable,
                "rejected" => Cause::GraphQlRejected,
                _ => return None,
            };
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
            Self::GraphQlDenied => "GraphQL access denied",
            Self::GraphQlTargetUnavailable => "GraphQL target unavailable",
            Self::GraphQlRejected => "GraphQL rejected",
            Self::HttpStatus(status) => return write!(out, "HTTP {status}"),
            Self::BackendFailure => "Backend failure",
        };
        out.write_str(label)
    }
}
