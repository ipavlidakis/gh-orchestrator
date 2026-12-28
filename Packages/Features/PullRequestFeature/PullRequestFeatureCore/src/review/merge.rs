//! One merge, or one change to auto-merge, bound to the head and base the viewer saw.
use crate::wire::AutoMerge;
pub use crate::wire::MergeMethod;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MergeAction {
    // The signed Swift enum encodes each case as an object.
    Merge {},
    EnableAutoMerge {},
    DisableAutoMerge {},
}

impl MergeAction {
    pub(super) fn failure(self) -> &'static str {
        match self {
            Self::Merge {} => "Couldn’t merge this pull request. ",
            Self::EnableAutoMerge {} => "Couldn’t turn on auto-merge. ",
            Self::DisableAutoMerge {} => "Couldn’t turn off auto-merge. ",
        }
    }
}

/// The signed service checks these values again before it sends the merge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeRequest {
    pub method: MergeMethod,
    pub action: MergeAction,
    #[serde(rename = "expectedHeadOID")]
    pub expected_head_oid: String,
    pub expected_base_ref_name: String,
    pub bypass_rules: bool,
}

impl MergeRequest {
    /// The label of the button that asks for, and then confirms, this change.
    pub fn title(&self) -> &'static str {
        match self.action {
            MergeAction::Merge {} if self.bypass_rules => "Bypass rules and merge",
            MergeAction::Merge {} => self.method.title(),
            MergeAction::EnableAutoMerge {} => "Enable auto-merge",
            MergeAction::DisableAutoMerge {} => "Disable auto-merge",
        }
    }

    /// What the change does, shown before the viewer confirms it.
    pub fn explanation(&self) -> String {
        if self.action == (MergeAction::DisableAutoMerge {}) {
            return "GitHub will not merge this pull request automatically.".into();
        }
        let mut text = vec![self.method.explanation()];
        if self.method != MergeMethod::Rebase {
            text.push("GitHub uses the repository’s default commit title and message.");
        }
        if self.action == (MergeAction::EnableAutoMerge {}) {
            text.push("GitHub merges when the required reviews and checks pass.");
        }
        if self.bypass_rules {
            text.push("This merge bypasses the branch rules that are not met.");
        }
        text.join("\n\n")
    }

    pub(super) fn applied(&self, update: &MergeUpdate) -> bool {
        let method = update
            .auto_merge_request
            .as_ref()
            .map(|auto| auto.merge_method);
        match self.action {
            MergeAction::Merge {} => update.state == "MERGED",
            MergeAction::EnableAutoMerge {} => {
                update.state == "MERGED" || (update.state == "OPEN" && method == Some(self.method))
            }
            MergeAction::DisableAutoMerge {} => update.state == "OPEN" && method.is_none(),
        }
    }
}

/// The state GitHub reports after a merge change. A summary read has the same fields.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeUpdate {
    pub id: String,
    pub state: String,
    pub auto_merge_request: Option<AutoMerge>,
}
