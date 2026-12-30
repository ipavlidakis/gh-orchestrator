//! What the user can do when an organization's policy denies access.

const MAC: bool = cfg!(target_os = "macos");

/// The Mac has an app with the name Terminal. The other systems have many.
macro_rules! run_in_terminal {
    ($mac:expr, $before:literal, $after:literal) => {
        if $mac {
            concat!($before, " in Terminal", $after)
        } else {
            concat!($before, " in a terminal", $after)
        }
    };
}

// `gh` can hold a token that another OAuth app issued.
const fn oauth_app_restricted(mac: bool) -> &'static str {
    run_in_terminal!(
        mac,
        "This organization has not approved the OAuth app that issued your gh token. Run “gh auth login”",
        " to sign in with GitHub CLI, then choose Reconnect in Settings → GitHub."
    )
}

const fn saml_required(mac: bool) -> &'static str {
    run_in_terminal!(
        mac,
        "This organization requires SAML single sign-on. Run “gh auth refresh”",
        " and authorize GitHub CLI for the organization, then choose Reconnect in Settings → GitHub."
    )
}

pub(crate) const OAUTH_APP_RESTRICTED: &str = oauth_app_restricted(MAC);
pub(crate) const SAML_REQUIRED: &str = saml_required(MAC);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_mac_names_its_terminal_app() {
        assert_eq!(
            oauth_app_restricted(true),
            "This organization has not approved the OAuth app that issued your gh token. Run “gh auth login” in Terminal to sign in with GitHub CLI, then choose Reconnect in Settings → GitHub."
        );
        assert_eq!(
            saml_required(true),
            "This organization requires SAML single sign-on. Run “gh auth refresh” in Terminal and authorize GitHub CLI for the organization, then choose Reconnect in Settings → GitHub."
        );
        for text in [oauth_app_restricted(false), saml_required(false)] {
            assert!(text.contains("” in a terminal "), "{text}");
        }
    }
}
