use crate::dashboard::tag;
use gh_models::dashboard::BackendFailure;
use serde_json::Value;

pub(crate) fn read_failure(failure: &Value) -> BackendFailure {
    if failure.get("diffRevisionChanged").is_some() {
        return BackendFailure::StaleReference;
    }
    if let Some(scope) = super::metadata::MissingScope::from_viewer(failure) {
        return BackendFailure::Request {
            status: None,
            message: scope.read_message().into(),
        };
    }
    let github = &failure["gitHub"]["_0"];
    let status = github
        .pointer("/httpStatus/_0")
        .and_then(Value::as_u64)
        .and_then(|code| u16::try_from(code).ok());
    match (tag(github), status) {
        ("missingSession", _) | (_, Some(401)) => BackendFailure::AuthenticationRequired,
        (_, Some(403)) => BackendFailure::AccessDenied,
        ("transportUnavailable", _) => BackendFailure::Request {
            status: None,
            message: "Could not reach GitHub. Check your connection.".into(),
        },
        ("invalidResponse", _) => BackendFailure::Request {
            status: None,
            message: "GitHub returned an unreadable response.".into(),
        },
        (_, Some(status)) => BackendFailure::Request {
            status: Some(status),
            message: format!("GitHub returned HTTP {status}."),
        },
        _ => BackendFailure::Unavailable,
    }
}
