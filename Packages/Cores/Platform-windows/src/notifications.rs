//! Whether Windows shows the toasts of the app.

use gh_platform::NotificationObstacle;
use windows::{
    UI::Notifications::{NotificationSetting, ToastNotificationManager},
    core::h,
};

/// `Off` when Windows shows no toast of the app. Before the first toast Windows can give no
/// answer, which counts as on.
pub fn notification_obstacle() -> Option<NotificationObstacle> {
    // The identity that the app gives its toasts.
    let id = h!("com.ipavlidakis.GHOrchestrator");
    let setting = ToastNotificationManager::CreateToastNotifierWithId(id)
        .and_then(|notifier| notifier.Setting());
    setting
        .is_ok_and(|setting| setting != NotificationSetting::Enabled)
        .then_some(NotificationObstacle::Off)
}

pub fn open_notification_settings() {
    crate::native::open("ms-settings:notifications");
}
