//! What the notification service of the session can do.

use crate::instance::block_on;
use gh_platform::NotificationObstacle;
use std::time::Duration;
use zbus::connection::Builder;

const NAME: &str = "org.freedesktop.Notifications";

/// Whether the service reads the body of a notification as markup. Without an answer it
/// counts as yes: then `<` is at worst shown as `&lt;`, and text is never read as markup.
pub fn notifications_read_markup() -> bool {
    capabilities(Duration::from_millis(500))
        .map_or(true, |list| list.iter().any(|name| name == "body-markup"))
}

/// `NoService` when nothing on the session bus answers as a notification service.
pub fn notification_obstacle() -> Option<NotificationObstacle> {
    // A service can start for this call, so it gets more time.
    capabilities(Duration::from_secs(3))
        .is_err()
        .then_some(NotificationObstacle::NoService)
}

fn capabilities(timeout: Duration) -> zbus::Result<Vec<String>> {
    block_on(async {
        let connection = Builder::session().method_timeout(timeout).build().await?;
        let path = "/org/freedesktop/Notifications";
        let reply = connection
            .call_method(Some(NAME), path, Some(NAME), "GetCapabilities", &())
            .await?;
        reply.body().deserialize()
    })
}
