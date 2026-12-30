//! Comparison with the replies of the Swift host.

use super::{Outcome, wire};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The golden replies of one capture, compared with the host's.
///
/// The permitted differences are the instants of the capture, the name of the engine capability
/// (`rustIntegratedFixture` in the signed fixture, `rustGitHub` in production) and random UUIDs.
/// Each side numbers those by first appearance, so a UUID must repeat where Swift's repeats.
pub struct Golden {
    pub replies: Value,
    compared: BTreeSet<String>,
    ours: Vec<Uuid>,
    theirs: Vec<Uuid>,
    /// The dashboard scope of the configure command, which is the `configuration` of a generation.
    configured: Option<Uuid>,
}

impl Golden {
    pub fn new(replies: Value, configured: Option<Uuid>) -> Self {
        Self {
            replies,
            compared: BTreeSet::new(),
            ours: Vec::new(),
            theirs: Vec::new(),
            configured,
        }
    }

    pub fn compare(&mut self, name: &str, mut reply: Value) {
        let mut expected = self.replies[name].clone();
        assert!(!expected.is_null(), "{name}");
        normalized(&mut reply, &mut self.ours, self.configured);
        normalized(&mut expected, &mut self.theirs, self.configured);
        assert_eq!(reply, expected, "{name}");
        self.compared.insert(name.to_owned());
    }

    pub fn check(&mut self, name: &str, outcome: Outcome) {
        self.compare(name, wire(outcome));
    }

    /// `inputs` are the golden keys that the test sends and does not compare.
    pub fn all_compared(&self, inputs: &[&str]) {
        let keys = self.replies.as_object().unwrap().keys();
        let unused: Vec<_> = keys
            .filter(|key| !self.compared.contains(*key) && !inputs.contains(&key.as_str()))
            .collect();
        assert!(unused.is_empty(), "{unused:?}");
    }
}

fn normalized(value: &mut Value, seen: &mut Vec<Uuid>, configured: Option<Uuid>) {
    match value {
        Value::String(text) if text == "rustIntegratedFixture" => *text = "rustGitHub".into(),
        Value::String(text) => {
            let Ok(id) = Uuid::parse_str(text) else {
                return;
            };
            *text = if Some(id) == configured {
                "<configured>".into()
            } else if id.as_u128() >> 64 == 0 {
                // The bridge counts its reference IDs from one.
                id.to_string()
            } else {
                let number = seen.iter().position(|other| *other == id);
                let number = number.unwrap_or_else(|| {
                    seen.push(id);
                    seen.len() - 1
                });
                format!("<uuid {number}>")
            };
        }
        Value::Array(values) => {
            for value in values {
                normalized(value, seen, configured);
            }
        }
        Value::Object(object) => {
            // A workspace build keeps the order of the keys, so sort them for the numbering.
            let mut entries: Vec<_> = object.iter_mut().collect();
            entries.sort_by_key(|(name, _)| name.as_str());
            for (name, value) in entries {
                if matches!(name.as_str(), "dashboardRefreshedAt" | "retryAt") {
                    assert!(value.as_f64().is_some(), "{name}");
                    *value = json!("<time>");
                } else {
                    normalized(value, seen, configured);
                }
            }
        }
        _ => {}
    }
}
