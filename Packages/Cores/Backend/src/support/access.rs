//! What the user can do when an organization's policy denies access.

// `gh` can hold a token that another OAuth app issued.
pub(crate) const OAUTH_APP_RESTRICTED: &str = "This organization has not approved the OAuth app that issued your gh token. Run “gh auth login” in Terminal to sign in with GitHub CLI, then choose Reconnect in Settings → GitHub.";
pub(crate) const SAML_REQUIRED: &str = "This organization requires SAML single sign-on. Run “gh auth refresh” in Terminal and authorize GitHub CLI for the organization, then choose Reconnect in Settings → GitHub.";
