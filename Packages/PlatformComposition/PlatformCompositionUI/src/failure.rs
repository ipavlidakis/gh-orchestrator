use crate::clock::now_ms;
use platform_composition_core::dashboard::{BackendFailure, QuotaBucket};
use pull_request_feature_core::REFRESH_KEY;

/// The same text for the pull request window, which refreshes with Command-R.
pub fn viewer_failure(error: &BackendFailure) -> String {
    match error {
        BackendFailure::Unavailable => {
            format!("GitHub service unavailable. Press {REFRESH_KEY} to retry.")
        }
        BackendFailure::StaleReference => {
            format!("The pull request changed. Press {REFRESH_KEY} to reload it.")
        }
        _ => failure(error),
    }
}

pub fn failure(error: &BackendFailure) -> String {
    match error {
        BackendFailure::Unavailable => "GitHub service unavailable. Refresh to retry.".into(),
        BackendFailure::Incompatible => "The bundled GitHub service could not be verified. Reopen a signed copy of GHOrchestrator.".into(),
        BackendFailure::AuthenticationRequired => "GitHub rejected the session. Choose Reconnect in Settings → GitHub.".into(),
        BackendFailure::AccessDenied => "GitHub denied access. Check your account permissions and retry.".into(),
        BackendFailure::Cancelled => "Request cancelled.".into(),
        BackendFailure::StaleReference => "The pull request changed. Refresh and try again.".into(),
        BackendFailure::RateLimited { bucket, retry_at_ms } => {
            let bucket = match bucket {
                QuotaBucket::Rest => "REST",
                QuotaBucket::GraphQl => "GraphQL",
                QuotaBucket::Secondary => "secondary",
            };
            let retry = retry_at_ms.map(|time| {
                let minutes = (time.saturating_sub(now_ms()).max(0) + 59_999) / 60_000;
                if minutes == 0 { " Try again now.".into() } else { format!(" Try again in {minutes} min.") }
            }).unwrap_or_default();
            format!("GitHub {bucket} rate limit reached.{retry}")
        }
        BackendFailure::Request { status, message } => {
            status.map_or_else(|| message.clone(), |status| format!("{message} HTTP {status}."))
        }
    }
}
