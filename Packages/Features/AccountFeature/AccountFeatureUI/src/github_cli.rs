use account_feature_core::{GitHubCliFailure as Failure, GitHubCliStatus as Status};

pub const DISCONNECT: &str =
    "Returns to your saved GitHub sign-in, if there is one. gh stays signed in.";
pub const CHOICE_FOOTER: &str = "With GitHub CLI, GHOrchestrator uses all the access that gh already has. It keeps the token in memory only.";
pub const CONNECTED_FOOTER: &str = "GHOrchestrator uses all the access that gh already has and keeps the token in memory only. Disconnect returns to your saved GitHub sign-in, if there is one. gh stays signed in.";

/// The state of the `gh` login and what the person can do about it.
pub fn message(status: Option<Status>) -> &'static str {
    match status {
        None => "Use the github.com account that gh is signed in to.",
        Some(Status::Checking) => "Checking for a gh login…",
        Some(Status::Available) => "gh is signed in to github.com on this Mac.",
        Some(Status::Connecting) => "Connecting with gh…",
        Some(Status::Failed(failure)) => match failure {
            Failure::Missing => {
                "gh was not found in the Homebrew or /usr/local folders. Install it from cli.github.com, then try again."
            }
            Failure::LoggedOut => {
                "gh is not signed in to github.com. Run “gh auth login” in Terminal, then try again."
            }
            Failure::Outdated => "This version of gh is too old. Update gh, then try again.",
            Failure::TimedOut => {
                "gh did not respond in time. Run “gh auth status” in Terminal, then try again."
            }
            Failure::Unusable => {
                "gh did not return a usable login. Run “gh auth status” in Terminal, then try again."
            }
            Failure::Rejected => {
                "GitHub rejected the gh login. Run “gh auth login” in Terminal, then try again."
            }
            Failure::Unverified => {
                "GitHub could not confirm the gh account. Check your connection, then try again."
            }
        },
    }
}
