use crate::{backend, platform};
use account_feature_core::AccountAction;
use gpui::App;

pub fn act(composition: &crate::Composition, action: AccountAction, cx: &mut App) {
    #[cfg(feature = "render-fixture")]
    if crate::fixture::account_action(composition, &action, cx) {
        return;
    }
    match action {
        AccountAction::SignIn => backend::sign_in(composition, cx),
        AccountAction::CancelSignIn => backend::cancel_sign_in(composition, cx),
        AccountAction::SignOut => backend::sign_out(composition, cx),
        AccountAction::Reconnect => backend::reconnect(composition, cx),
        AccountAction::UseGitHubCli => backend::connect_github_cli(composition, cx),
        AccountAction::CheckGitHubCli => backend::check_github_cli(composition, cx),
        AccountAction::CopyCode(code) => platform::copy(&code),
        AccountAction::OpenVerificationPage(url) => platform::open_url(&url),
    }
}
