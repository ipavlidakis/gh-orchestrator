//! Changes to the stage, open, archived or locked state of the pull request.
use crate::wire::LifecycleStatus;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LifecycleChange {
    ReadyForReview,
    ConvertToDraft,
    Close,
    Reopen,
    Archive,
    Unarchive,
    Lock,
    Unlock,
}

impl LifecycleChange {
    /// Every change, in the order the sidebar lists them.
    pub const ALL: [Self; 8] = [
        Self::ReadyForReview,
        Self::ConvertToDraft,
        Self::Close,
        Self::Reopen,
        Self::Archive,
        Self::Unarchive,
        Self::Lock,
        Self::Unlock,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::ReadyForReview => "Ready for review",
            Self::ConvertToDraft => "Convert to draft",
            Self::Close => "Close pull request",
            Self::Reopen => "Reopen pull request",
            Self::Archive => "Archive pull request",
            Self::Unarchive => "Unarchive pull request",
            Self::Lock => "Lock conversation",
            Self::Unlock => "Unlock conversation",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::ReadyForReview => "checkmark.circle",
            Self::ConvertToDraft => "circle.dashed",
            Self::Close => "xmark.circle",
            Self::Reopen => "arrow.counterclockwise",
            Self::Archive | Self::Unarchive => "archivebox",
            Self::Lock => "lock",
            Self::Unlock => "lock.open",
        }
    }

    /// The question to ask before a change that ends work on the pull request.
    pub fn confirmation(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Close => Some((
                "Close this pull request?",
                "You can reopen it later on GitHub or from this window.",
            )),
            Self::Archive => Some((
                "Archive this pull request?",
                "GitHub closes the pull request and marks it as archived.",
            )),
            _ => None,
        }
    }

    /// The start of the message after GitHub refuses the change.
    pub(super) fn failure(self) -> &'static str {
        match self {
            Self::ReadyForReview => "Couldn’t mark this pull request ready for review. ",
            Self::ConvertToDraft => "Couldn’t convert this pull request to a draft. ",
            Self::Close => "Couldn’t close this pull request. ",
            Self::Reopen => "Couldn’t reopen this pull request. ",
            Self::Archive => "Couldn’t archive this pull request. ",
            Self::Unarchive => "Couldn’t unarchive this pull request. ",
            Self::Lock => "Couldn’t lock this conversation. ",
            Self::Unlock => "Couldn’t unlock this conversation. ",
        }
    }

    pub(super) fn applied(self, status: &LifecycleStatus) -> bool {
        match self {
            Self::ReadyForReview => !status.is_draft,
            Self::ConvertToDraft => status.is_draft,
            Self::Close => status.state == "CLOSED",
            Self::Reopen => status.state == "OPEN",
            Self::Archive => status.is_archived == Some(true),
            Self::Unarchive => status.is_archived == Some(false),
            Self::Lock => status.locked == Some(true),
            Self::Unlock => status.locked == Some(false),
        }
    }
}
