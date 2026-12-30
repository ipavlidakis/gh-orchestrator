//! The `diagnostics` subscription: the request history of the session.

use super::Engine;
use serde_json::{Value, json};
use uuid::Uuid;

impl Engine {
    /// Returns whether the history changed since the last delivery, and the feed with it.
    pub(super) fn deliver_diagnostics(
        &mut self,
        scope: u64,
    ) -> Result<(bool, (Option<Uuid>, Value)), &'static str> {
        let session = self.session.as_ref().ok_or("signedOut")?;
        let feed = self.feeds.get_mut(&scope).ok_or("expiredReference")?;
        let (revision, records) = session.history.snapshot();
        let changed = feed.seen != Some((0, revision));
        feed.seen = Some((0, revision));
        let (configuration, epoch) = session.dashboard.generation();
        let state = json!({
            "checkpoint": {
                "incarnation": Uuid::from_u128(self.runtime),
                "generation": {
                    "account": Uuid::from_u128(session.scope.account),
                    "configuration": configuration, "epoch": epoch,
                },
                "scope": {"diagnostics": {}}, "revision": revision,
            },
            "snapshot": {"diagnostics": {"_0": records}},
            "notifications": [],
            "changed": changed,
        });
        Ok((
            changed,
            (Some(session.authority), json!({"feed": {"_0": state}})),
        ))
    }
}
