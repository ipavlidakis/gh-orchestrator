use crate::{dispatch, platform, settings};
pub use notifications_feature_core::{Configuration, Schedule};
pub use notifications_feature_macos::{
    focus_search, permission, repository_menu, system_settings, toolbar,
};
use platform_composition_core::frontend::Event;
use uuid::Uuid;

pub fn install(composition: &crate::Composition, _: &mut gpui::App) {
    let composition = std::rc::Rc::downgrade(composition);
    notifications_feature_macos::install(move |event| {
        let Some(composition) = composition.upgrade() else {
            return;
        };
        let composition = &composition;
        platform::update(|cx| match event {
            notifications_feature_macos::Event::Clicked(url) => {
                dispatch(composition, Event::NotificationClicked(url.to_owned()), cx)
            }
            event => settings::notification_event(composition, event, cx),
        });
    });
}

pub fn activate(_: &crate::Composition, scope: Option<Uuid>) {
    notifications_feature_macos::activate(scope.map(|scope| scope.to_string()).as_deref());
}
