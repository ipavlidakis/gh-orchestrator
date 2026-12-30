use account_feature_core::GitHubCliFailure as Failure;

pub const FOOTER: &str = "GHOrchestrator uses all the access that gh already has and keeps the token in memory only. To use another account, change it in gh, then choose Reconnect.";

// The folders are the ones that the backend looks in on macOS. It also reads
// `PATH` on the other systems.
#[cfg(target_os = "macos")]
const MISSING: &str = "gh was not found in the Homebrew or /usr/local folders. Install it from cli.github.com, then try again.";
#[cfg(not(target_os = "macos"))]
const MISSING: &str =
    "GitHub CLI (gh) was not found. Install it from cli.github.com, then try again.";

/// The Mac has an app with the name Terminal. The other systems have many.
macro_rules! run_in_terminal {
    ($mac:expr, $before:literal) => {
        if $mac {
            concat!($before, " in Terminal, then try again.")
        } else {
            concat!($before, " in a terminal, then try again.")
        }
    };
}

/// Why `gh` is not connected and what the person can do about it.
pub fn message(failure: Option<Failure>) -> &'static str {
    text(failure, cfg!(target_os = "macos"))
}

fn text(failure: Option<Failure>, mac: bool) -> &'static str {
    match failure {
        None => "GHOrchestrator uses the github.com account that gh is signed in to.",
        Some(Failure::Missing) => MISSING,
        Some(Failure::LoggedOut) => {
            run_in_terminal!(
                mac,
                "gh is not signed in to github.com. Run “gh auth login”"
            )
        }
        Some(Failure::Outdated) => "This version of gh is too old. Update gh, then try again.",
        Some(Failure::TimedOut) => {
            run_in_terminal!(mac, "gh did not respond in time. Run “gh auth status”")
        }
        Some(Failure::Unusable) => {
            run_in_terminal!(
                mac,
                "gh did not return a usable login. Run “gh auth status”"
            )
        }
        Some(Failure::Rejected) => {
            run_in_terminal!(mac, "GitHub rejected the gh login. Run “gh auth login”")
        }
        Some(Failure::Unverified) => {
            "GitHub could not confirm the gh account. Check your connection, then try again."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_mac_names_its_terminal_app() {
        for (failure, start) in [
            (
                Failure::LoggedOut,
                "gh is not signed in to github.com. Run “gh auth login”",
            ),
            (
                Failure::TimedOut,
                "gh did not respond in time. Run “gh auth status”",
            ),
            (
                Failure::Unusable,
                "gh did not return a usable login. Run “gh auth status”",
            ),
            (
                Failure::Rejected,
                "GitHub rejected the gh login. Run “gh auth login”",
            ),
        ] {
            assert_eq!(
                text(Some(failure), true),
                format!("{start} in Terminal, then try again.")
            );
            assert_eq!(
                text(Some(failure), false),
                format!("{start} in a terminal, then try again.")
            );
        }
    }
}
