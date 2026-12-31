//! What a person reads when a read of the pull request fails.
use super::*;
use crate::REFRESH_KEY;

pub(super) fn error_text(resource: &Resource, error: &BackendFailure) -> String {
    match error {
        BackendFailure::AuthenticationRequired => {
            "Connect GitHub CLI in Settings → GitHub to load the pull request.".into()
        }
        BackendFailure::AccessDenied => "GitHub denied access to this pull request.".into(),
        BackendFailure::StaleReference => {
            format!("The pull request changed. Press {REFRESH_KEY} to reload it.")
        }
        BackendFailure::RateLimited { .. } => {
            format!("Rate limited. Wait, then press {REFRESH_KEY}.")
        }
        BackendFailure::Request { message, .. } if *resource == Resource::Patch => {
            format!("The diff could not be loaded. {message}")
        }
        BackendFailure::Request { message, .. } => message.clone(),
        _ if *resource == Resource::Commits => "The commits could not be loaded.".into(),
        _ if *resource == Resource::CommitFiles => "The commit could not be loaded.".into(),
        _ if *resource == Resource::Patch => "The diff could not be loaded.".into(),
        _ if matches!(resource, Resource::FileText(..)) => "The lines could not be loaded.".into(),
        _ if *resource == Resource::FileThreads => {
            "File review threads could not be loaded.".into()
        }
        _ if *resource == Resource::Files => "The changed files could not be loaded.".into(),
        _ => format!("The pull request read did not finish. Press {REFRESH_KEY} to try again."),
    }
}
