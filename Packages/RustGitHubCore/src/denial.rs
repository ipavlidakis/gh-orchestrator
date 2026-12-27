//! Why an organization's policy denied a request that the account could otherwise make.

use crate::json;

// GitHub has no structured flag for this denial.
const OAUTH_APP_RESTRICTED: &str = "organization has enabled OAuth App access restrictions";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Denial {
    /// The organization has not approved the OAuth app that issued the token.
    OAuthAppRestricted,
    SamlRequired,
    IpNotAllowed,
}

impl Denial {
    pub(crate) fn is_oauth_app_restriction(message: &str) -> bool {
        message.contains(OAUTH_APP_RESTRICTED)
    }

    /// Classifies a REST 403. `sso` is the `x-github-sso` header. Returns `None` for a denial
    /// that GitHub does not explain.
    pub fn from_rest(sso: Option<&str>, body: &[u8], maximum_bytes: usize) -> Option<Self> {
        if sso.is_some_and(|value| value.trim_start().starts_with("required")) {
            return Some(Self::SamlRequired);
        }
        let body = json::parse(body, maximum_bytes).ok()?;
        let message = body.get("message")?.as_str()?;
        if message.contains("organization SAML enforcement") {
            Some(Self::SamlRequired)
        } else if message.contains("IP allow list enabled") {
            Some(Self::IpNotAllowed)
        } else if Self::is_oauth_app_restriction(message) {
            Some(Self::OAuthAppRestricted)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_only_the_denials_that_github_identifies() {
        let classify = |sso, message: &str| {
            Denial::from_rest(
                sso,
                format!(r#"{{"message":"{message}"}}"#).as_bytes(),
                1024,
            )
        };
        let prefix = "Although you appear to have the correct authorization credentials, the `Orbit` organization has";
        assert_eq!(
            classify(
                Some("required; url=https://github.com/orgs/Orbit/sso"),
                "Forbidden"
            ),
            Some(Denial::SamlRequired)
        );
        assert_eq!(
            classify(
                None,
                "Resource protected by organization SAML enforcement. You must grant your OAuth token access to this organization."
            ),
            Some(Denial::SamlRequired)
        );
        assert_eq!(
            classify(
                None,
                &format!(
                    "{prefix} an IP allow list enabled, and your IP address is not permitted to access this resource."
                )
            ),
            Some(Denial::IpNotAllowed)
        );
        assert_eq!(
            classify(
                None,
                &format!(
                    "{prefix} enabled OAuth App access restrictions, meaning that data access to third-parties is limited."
                )
            ),
            Some(Denial::OAuthAppRestricted)
        );
        assert_eq!(
            classify(None, "Resource not accessible by integration"),
            None
        );
        assert_eq!(
            classify(Some("partial-results; organizations=1"), "Forbidden"),
            None
        );
        assert_eq!(Denial::from_rest(None, b"<html>", 1024), None);
    }
}
