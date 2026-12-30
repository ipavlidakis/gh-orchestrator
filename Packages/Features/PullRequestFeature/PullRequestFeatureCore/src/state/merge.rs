//! Whether the loaded summary lets the viewer merge, and why not.
use super::*;
use crate::{
    checks::{CheckGroup, counts},
    review::{MergeAction, MergeRequest, MergeUpdate, Phase, Target},
};

/// The merge state GitHub reports for the loaded head commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeStatus {
    Ready,
    Blocked,
    Conflicts,
    Draft,
    Merged,
    Closed,
    /// The summary is not loaded, or GitHub is still calculating the result.
    Unknown,
}

impl MergeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Able to merge",
            Self::Blocked => "Merging is blocked",
            Self::Conflicts => "Merge conflicts",
            Self::Draft => "Draft",
            Self::Merged => "Merged",
            Self::Closed => "Closed",
            Self::Unknown => "Checking merge status",
        }
    }
}

impl State {
    pub fn merge_status(&self) -> MergeStatus {
        let Some(summary) = &self.summary else {
            return MergeStatus::Unknown;
        };
        match summary.state.as_str() {
            "MERGED" => return MergeStatus::Merged,
            "CLOSED" => return MergeStatus::Closed,
            _ => {}
        }
        match summary.mergeable.as_str() {
            "CONFLICTING" => return MergeStatus::Conflicts,
            _ if summary.is_draft => return MergeStatus::Draft,
            "MERGEABLE" => {}
            _ => return MergeStatus::Unknown,
        }
        match summary.merge_state_status.as_deref() {
            Some("CLEAN" | "HAS_HOOKS" | "UNSTABLE") => MergeStatus::Ready,
            Some("BLOCKED" | "BEHIND") => MergeStatus::Blocked,
            _ => MergeStatus::Unknown,
        }
    }

    /// Only the reasons GitHub reports, with the main one first. The API does not name the unmet branch rules.
    pub fn merge_reasons(&self) -> Vec<String> {
        let Some(summary) = &self.summary else {
            return Vec::new();
        };
        let base = &summary.base_ref_name;
        let no_conflicts = format!("This branch has no conflicts with {base}.");
        match self.merge_status() {
            MergeStatus::Ready => {
                let mut reasons = vec![no_conflicts];
                if summary.merge_state_status.as_deref() == Some("UNSTABLE") {
                    let rows = &self.checks.rows;
                    let counts = counts(&rows.rows);
                    let pending = rows.paging.next.is_none()
                        && counts[CheckGroup::Failing as usize] == 0
                        && counts[CheckGroup::Pending as usize] > 0;
                    let reason = if pending {
                        "Some checks that are not required are still in progress."
                    } else {
                        "Some checks that are not required did not pass."
                    };
                    reasons.insert(0, reason.into());
                }
                reasons
            }
            MergeStatus::Blocked if summary.merge_state_status.as_deref() == Some("BEHIND") => {
                vec![
                    format!("This branch is out of date with {base}. Update it before you merge."),
                    no_conflicts,
                ]
            }
            MergeStatus::Blocked => vec![
                match summary.review_decision.as_deref() {
                    Some("CHANGES_REQUESTED") => "A reviewer requested changes.".into(),
                    Some("REVIEW_REQUIRED") => "An approving review is required.".into(),
                    _ => format!("The branch rules for {base} are not met."),
                },
                no_conflicts,
            ],
            MergeStatus::Draft => {
                let mut reasons = vec!["Draft pull requests cannot be merged.".into()];
                if summary.mergeable == "MERGEABLE" {
                    reasons.push(no_conflicts);
                }
                reasons
            }
            MergeStatus::Closed => {
                vec!["This pull request was closed without a merge.".into()]
            }
            MergeStatus::Unknown => {
                vec![format!(
                    "GitHub has not calculated the result yet. Press {} in a moment.",
                    crate::REFRESH_KEY
                )]
            }
            _ => Vec::new(),
        }
    }

    /// The methods the repository allows, with squash first.
    pub fn merge_methods(&self) -> Vec<MergeMethod> {
        self.summary
            .as_ref()
            .and_then(|summary| summary.repository.as_ref())
            .map(ReviewRepository::merge_methods)
            .unwrap_or_default()
    }

    /// The method the viewer chose, or the first one the repository allows.
    pub fn merge_method(&self, chosen: Option<MergeMethod>) -> Option<MergeMethod> {
        let methods = self.merge_methods();
        chosen
            .filter(|method| methods.contains(method))
            .or(methods.first().copied())
    }

    /// The progress of a merge change, and whether it still runs.
    pub fn merge_progress(&self) -> Option<(&'static str, bool)> {
        let Some(Target::Merge(request)) = self.writes.pending_target() else {
            return None;
        };
        Some(match self.writes.phase()? {
            Phase::Sending if request.action == (MergeAction::Merge {}) => ("Merging…", true),
            Phase::Sending => ("Changing auto-merge…", true),
            Phase::Checking => ("Checking the result on GitHub…", true),
            Phase::Uncertain => ("GitHub has yet to confirm this change.", false),
        })
    }

    /// Whether the viewer may skip branch rules that block this merge.
    pub fn can_bypass_rules(&self) -> bool {
        self.merge_status() == MergeStatus::Blocked
            && self.can_write()
            && self.summary.as_ref().is_some_and(|summary| {
                summary.viewer_can_merge_as_admin == Some(true)
                    && summary.is_merge_queue_enabled == Some(false)
            })
    }

    /// Binds a change to the loaded head and base, if GitHub would accept it now.
    pub fn merge_request(
        &self,
        action: MergeAction,
        method: MergeMethod,
        bypass_rules: bool,
    ) -> Option<MergeRequest> {
        let summary = self.summary.as_ref()?;
        let request = MergeRequest {
            method,
            action,
            expected_head_oid: summary.head_ref_oid.clone()?,
            expected_base_ref_name: summary.base_ref_name.clone(),
            bypass_rules,
        };
        self.permits_merge(&request).then_some(request)
    }

    pub(super) fn permits_merge(&self, request: &MergeRequest) -> bool {
        let Some(summary) = &self.summary else {
            return false;
        };
        if self.loading(&Resource::Summary)
            || self.errors.contains_key(&Resource::Summary)
            || summary.id.as_ref().is_none_or(String::is_empty)
            || request.expected_head_oid.is_empty()
            || summary.head_ref_oid.as_ref() != Some(&request.expected_head_oid)
            || summary.base_ref_name != request.expected_base_ref_name
        {
            return false;
        }
        let scheduled = summary
            .auto_merge_request
            .as_ref()
            .map(|auto| auto.merge_method);
        if request.action == (MergeAction::DisableAutoMerge {}) {
            return !request.bypass_rules
                && summary.state == "OPEN"
                && summary.viewer_can_disable_auto_merge == Some(true)
                && scheduled == Some(request.method);
        }
        let status = self.merge_status();
        if summary.mergeable != "MERGEABLE"
            || summary.state != "OPEN"
            || summary.is_draft
            || summary.is_merge_queue_enabled != Some(false)
            || !self.can_write()
            || !self.merge_methods().contains(&request.method)
        {
            return false;
        }
        if request.action == (MergeAction::EnableAutoMerge {}) {
            return !request.bypass_rules
                && scheduled.is_none()
                && summary.viewer_can_enable_auto_merge == Some(true)
                && summary
                    .repository
                    .as_ref()
                    .is_some_and(|repository| repository.auto_merge_allowed);
        }
        if request.bypass_rules {
            self.can_bypass_rules()
        } else {
            status == MergeStatus::Ready
        }
    }

    /// Asks the viewer to confirm. Nothing is sent until then.
    pub fn open_merge(&mut self, request: MergeRequest) {
        if self.permits_merge(&request) {
            self.writes.open(Target::Merge(request));
        }
    }

    pub(super) fn apply_merge(&mut self, update: MergeUpdate) {
        if let Some(summary) = &mut self.summary {
            summary.state = update.state;
            summary.auto_merge_request = update.auto_merge_request;
        }
        self.reload_after_status_change();
    }
}
