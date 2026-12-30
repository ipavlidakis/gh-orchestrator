//! The eight reactions of GitHub on a comment.

use serde::Deserialize;
use serde_json::{Value, json};

/// The name GitHub uses, its picture and its spoken name, in GitHub's order.
pub struct Content;

impl Content {
    pub const ALL: [(&str, &str, &str); 8] = [
        ("THUMBS_UP", "👍", "Thumbs up"),
        ("THUMBS_DOWN", "👎", "Thumbs down"),
        ("LAUGH", "😄", "Laugh"),
        ("HOORAY", "🎉", "Hooray"),
        ("CONFUSED", "😕", "Confused"),
        ("HEART", "❤️", "Heart"),
        ("ROCKET", "🚀", "Rocket"),
        ("EYES", "👀", "Eyes"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub subject: String,
    pub content: &'static str,
    pub added: bool,
}

impl Reaction {
    pub(super) fn operation(&self) -> (&'static str, Value, &'static str) {
        (
            "setReaction",
            json!({"subjectID":self.subject,"content":self.content,"added":self.added}),
            "reaction",
        )
    }

    /// The answer counts only when it shows what was asked for.
    pub(super) fn outcome(&self, value: Value) -> Option<Reactions> {
        let actual: Reactions = serde_json::from_value(value).ok()?;
        (actual.id == self.subject && actual.has(self.content) == self.added).then_some(actual)
    }
}

/// The reactions of one comment, as GitHub reports them.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reactions {
    pub id: String,
    pub viewer_can_react: bool,
    pub reaction_groups: Value,
}

impl Reactions {
    pub fn has(&self, content: &str) -> bool {
        reacted(Some(&self.reaction_groups), content)
    }
}

/// Whether the person's reaction is among these groups.
pub(crate) fn reacted(groups: Option<&Value>, content: &str) -> bool {
    groups
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|group| group["content"] == content && group["viewerHasReacted"] == true)
}
