use crate::{dispatch, platform, settings};
use gh_rust_frontend::frontend::Event;
pub use notifications_feature_core::{Configuration, Schedule};
pub use notifications_feature_macos::{permission, repository_menu, system_settings, toolbar};
use uuid::Uuid;

pub fn install() {
    notifications_feature_macos::install(|event| {
        platform::update(|cx| match event {
            notifications_feature_macos::Event::Clicked(url) => {
                dispatch(Event::NotificationClicked(url.to_owned()), cx)
            }
            event => settings::notification_event(event, cx),
        });
    });
}

pub fn activate(scope: Option<Uuid>) {
    notifications_feature_macos::activate(scope.map(|scope| scope.to_string()).as_deref());
}
