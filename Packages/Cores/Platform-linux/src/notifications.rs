//! What the notification service of the session can do.

use crate::instance::block_on;
use std::time::Duration;
use zbus::connection::Builder;

const NAME: &str = "org.freedesktop.Notifications";

/// Whether the service reads the body of a notification as markup. Without an answer it
/// counts as yes: then `<` is at worst shown as `&lt;`, and text is never read as markup.
pub fn notifications_read_markup() -> bool {
    let capabilities = async || -> zbus::Result<Vec<String>> {
        let connection = Builder::session()
            .method_timeout(Duration::from_millis(500))
            .build()
            .await?;
        let path = "/org/freedesktop/Notifications";
        let reply = connection
            .call_method(Some(NAME), path, Some(NAME), "GetCapabilities", &())
            .await?;
        reply.body().deserialize()
    };
    block_on(capabilities()).map_or(true, |list| list.iter().any(|name| name == "body-markup"))
}
