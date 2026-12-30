//! One open scope of a session.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

/// One open scope and what its caller has received on it.
#[derive(Default)]
pub(super) struct Feed {
    /// Settings reads are bound to this kind of scope.
    pub(super) repositories: bool,
    /// Only a pull request scope has one, and then its bridge binding.
    pub(super) viewer: Option<crate::viewer::Address>,
    pub(super) binding: Option<u64>,
    pub(super) diagnostics: bool,
    /// Only a notification scope, and then the bridge cursor of its last delivery.
    pub(super) notifications: bool,
    pub(super) after: Vec<u8>,
    /// Only a dashboard scope has one.
    pub(super) category: Option<&'static str>,
    /// Epoch and revision of the last delivery.
    pub(super) seen: Option<(u64, u64)>,
    pub(super) snapshot: Value,
    pub(super) refreshed_at: Option<Value>,
    /// Frontend handles by reference ID, each with the reference that it stands for.
    pub(super) handles: BTreeMap<String, (Value, Uuid)>,
}

impl Feed {
    pub(super) fn new(
        category: Option<&'static str>,
        repositories: bool,
        diagnostics: bool,
    ) -> Self {
        Self {
            category,
            repositories,
            diagnostics,
            ..Self::default()
        }
    }

    pub(super) fn forget(&mut self) {
        let (viewer, binding) = (self.viewer.take(), self.binding);
        let notifications = self.notifications;
        *self = Self::new(self.category, self.repositories, self.diagnostics);
        (self.viewer, self.binding) = (viewer, binding);
        self.notifications = notifications;
    }

    /// The reference and checks rollup of the delivered row that has `handle`.
    pub(super) fn row(&self, handle: Uuid) -> Option<(Value, String)> {
        let (reference, _) = self.handles.values().find(|(_, other)| *other == handle)?;
        let row = self.rows().find(|row| row["reference"] == *reference)?;
        Some((reference.clone(), row["checks"].as_str()?.to_owned()))
    }

    /// Whether the delivered listing holds exactly this reference.
    pub(super) fn lists(&self, reference: &Value) -> bool {
        self.rows().any(|row| row["reference"] == *reference)
    }

    fn rows(&self) -> impl Iterator<Item = &Value> {
        let rows = self.snapshot.as_object().and_then(|cases| {
            let payload = cases.values().next()?;
            payload.get("_0").or_else(|| payload.get("lastGood"))
        });
        rows.and_then(Value::as_array).into_iter().flatten()
    }

    /// Keeps the handle of each unchanged reference and returns the rows' handles in order.
    pub(super) fn references(&mut self) -> Vec<Value> {
        let rows: Vec<Value> = self.rows().cloned().collect();
        let previous = std::mem::take(&mut self.handles);
        let mut references = Vec::new();
        for row in &rows {
            let Some(id) = row["reference"]["id"].as_str() else {
                continue;
            };
            let handle = match previous.get(id) {
                Some((reference, handle)) if *reference == row["reference"] => *handle,
                _ => Uuid::new_v4(),
            };
            self.handles
                .insert(id.to_owned(), (row["reference"].clone(), handle));
            references.push(json!({"address": row["address"], "handle": handle}));
        }
        references
    }
}
