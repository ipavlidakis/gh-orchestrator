//! The notices of one notification scope.

use super::Engine;
use crate::dashboard::notices;
use serde_json::{Value, json};
use uuid::Uuid;

const NOTIFICATIONS: u32 = 3;

impl Engine {
    /// The notices since the last delivery. A new scope starts quietly at the current one.
    pub(super) fn deliver_notifications(
        &mut self,
        scope: u64,
    ) -> Result<(bool, (Option<Uuid>, Value)), &'static str> {
        let authority = self.session.as_ref().ok_or("signedOut")?.authority;
        let feed = self.feeds.get(&scope).ok_or("expiredReference")?;
        let after = feed.after.clone();
        let (after, notices) = notices(&self.query(NOTIFICATIONS, &after)?)?;
        self.feeds.get_mut(&scope).ok_or("expiredReference")?.after = after;
        let changed = !notices.is_empty();
        let reply = json!({"feed": {"_0": {"notifications": notices, "changed": changed}}});
        Ok((changed, (Some(authority), reply)))
    }
}
