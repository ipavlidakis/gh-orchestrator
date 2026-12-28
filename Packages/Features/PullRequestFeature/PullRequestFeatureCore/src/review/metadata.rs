//! Changes to the pull request fields in the page header and the sidebar.
use crate::wire::{Page, ReviewRequest};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Reviewers,
}

impl Field {
    pub fn title(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Reviewers => "Reviewers",
        }
    }

    /// The start of the message after GitHub refuses the change.
    pub(super) fn failure(self) -> &'static str {
        match self {
            Self::Title => "Couldn’t change the title. ",
            Self::Reviewers => "Couldn’t request reviewers. ",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MetadataEdit {
    pub(crate) pull_request: String,
    pub(crate) change: MetadataChange,
}

#[derive(Clone, Debug)]
pub enum MetadataChange {
    Title {
        title: String,
        body: String,
        expected_title: String,
    },
    Reviewers {
        users: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
pub struct TitleReceipt {
    id: String,
    pub title: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewersReceipt {
    id: String,
    pub review_requests: Page<ReviewRequest>,
}

impl ReviewersReceipt {
    fn requests(&self, user: &str) -> bool {
        self.review_requests.nodes.iter().any(|request| {
            request
                .requested_reviewer
                .as_ref()
                .is_some_and(|reviewer| reviewer.id.as_deref() == Some(user))
        })
    }
}

#[derive(Debug)]
pub enum MetadataReceipt {
    Title(TitleReceipt),
    Reviewers(ReviewersReceipt),
}

impl MetadataEdit {
    pub fn field(&self) -> Field {
        match self.change {
            MetadataChange::Title { .. } => Field::Title,
            MetadataChange::Reviewers { .. } => Field::Reviewers,
        }
    }

    pub(super) fn operation(&self) -> (&'static str, Value, &'static str) {
        match &self.change {
            MetadataChange::Title {
                title,
                body,
                expected_title,
            } => (
                "updateText",
                json!({"title":title,"body":body,"expectedTitle":expected_title,"expectedBody":body}),
                "text",
            ),
            MetadataChange::Reviewers { users } => {
                ("requestReviewers", json!({"userIDs":users}), "reviewers")
            }
        }
    }

    /// Reads the write receipt, or the summary that confirms a lost response.
    pub(super) fn outcome(&self, value: Value) -> Option<MetadataReceipt> {
        match &self.change {
            MetadataChange::Title { title, .. } => {
                let receipt: TitleReceipt = serde_json::from_value(value).ok()?;
                (receipt.id == self.pull_request && &receipt.title == title)
                    .then_some(MetadataReceipt::Title(receipt))
            }
            MetadataChange::Reviewers { users } => {
                let receipt: ReviewersReceipt = serde_json::from_value(value).ok()?;
                (receipt.id == self.pull_request && users.iter().all(|user| receipt.requests(user)))
                    .then_some(MetadataReceipt::Reviewers(receipt))
            }
        }
    }

    pub(super) fn left_unchanged(&self, value: &Value) -> bool {
        match &self.change {
            MetadataChange::Title { expected_title, .. } => {
                value["title"] == expected_title.as_str()
            }
            MetadataChange::Reviewers { users } => {
                ReviewersReceipt::deserialize(value).is_ok_and(|receipt| {
                    receipt.id == self.pull_request
                        && !users.iter().any(|user| receipt.requests(user))
                })
            }
        }
    }
}
