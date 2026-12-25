use crate::{backend, platform};
use account_feature_core::AccountAction;
use gpui::App;

pub fn act(action: AccountAction, cx: &mut App) {
    match action {
        AccountAction::SignIn => backend::sign_in(cx),
        AccountAction::CancelSignIn => backend::cancel_sign_in(cx),
        AccountAction::SignOut => backend::sign_out(cx),
        AccountAction::Reconnect => backend::start(cx),
        AccountAction::CopyCode(code) => platform::copy(&code),
        AccountAction::OpenVerificationPage(url) => platform::open_url(&url),
    }
}
