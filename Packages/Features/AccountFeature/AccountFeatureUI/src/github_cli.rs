use account_feature_core::GitHubCliFailure as Failure;

pub const FOOTER: &str = "GHOrchestrator uses all the access that gh already has and keeps the token in memory only. To use another account, change it in gh, then choose Reconnect.";

// The folders are the ones that the backend looks in on macOS. It also reads
// `PATH` on the other systems.
#[cfg(target_os = "macos")]
const MISSING: &str = "gh was not found in the Homebrew or /usr/local folders. Install it from cli.github.com, then try again.";
#[cfg(not(target_os = "macos"))]
const MISSING: &str =
    "GitHub CLI (gh) was not found. Install it from cli.github.com, then try again.";

/// Why `gh` is not connected and what the person can do about it.
pub fn message(failure: Option<Failure>) -> &'static str {
    match failure {
        None => "GHOrchestrator uses the github.com account that gh is signed in to.",
        Some(Failure::Missing) => MISSING,
        Some(Failure::LoggedOut) => {
            "gh is not signed in to github.com. Run “gh auth login” in Terminal, then try again."
        }
        Some(Failure::Outdated) => "This version of gh is too old. Update gh, then try again.",
        Some(Failure::TimedOut) => {
            "gh did not respond in time. Run “gh auth status” in Terminal, then try again."
        }
        Some(Failure::Unusable) => {
            "gh did not return a usable login. Run “gh auth status” in Terminal, then try again."
        }
        Some(Failure::Rejected) => {
            "GitHub rejected the gh login. Run “gh auth login” in Terminal, then try again."
        }
        Some(Failure::Unverified) => {
            "GitHub could not confirm the gh account. Check your connection, then try again."
        }
    }
}
