//! Changes to the pull request fields in the page header and the sidebar.
use crate::wire::metadata::{Metadata, MetadataChange, ProjectItem, ProjectUpdate, ReviewRequests};
use crate::wire::{Page, ReviewRequest};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Reviewers,
    Assignees,
    Labels,
    Projects,
    /// The Status of one project item.
    Status,
    Milestone,
}

impl Field {
    pub fn title(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Reviewers => "Reviewers",
            Self::Assignees => "Assignees",
            Self::Labels => "Labels",
            Self::Projects => "Projects",
            Self::Status => "Status",
            Self::Milestone => "Milestone",
        }
    }

    /// The start of the message after GitHub refuses the change.
    pub(super) fn failure(self) -> String {
        format!("Couldn’t change the {}. ", self.title().to_lowercase())
    }
}

#[derive(Clone, Debug)]
pub struct MetadataEdit {
    pub(crate) pull_request: String,
    pub(crate) edit: Edit,
}

#[derive(Clone, Debug)]
pub enum Edit {
    Title {
        title: String,
        body: String,
        expected_title: String,
    },
    /// Adds reviewers without the scope that reads teams.
    RequestReviewers(Vec<String>),
    Sidebar(MetadataChange),
}

#[derive(Debug, Deserialize)]
pub struct TitleReceipt {
    id: String,
    pub title: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
}

#[derive(Debug)]
pub enum MetadataReceipt {
    Title(TitleReceipt),
    Reviewers(ReviewRequests),
    /// The assignees, labels and milestone.
    Values(Metadata),
    Project(ProjectUpdate),
}

impl MetadataEdit {
    pub fn field(&self) -> Field {
        match &self.edit {
            Edit::Title { .. } => Field::Title,
            Edit::RequestReviewers(_) => Field::Reviewers,
            Edit::Sidebar(change) => match change {
                MetadataChange::Reviewers { .. } => Field::Reviewers,
                MetadataChange::Assignees { .. } => Field::Assignees,
                MetadataChange::Labels { .. } => Field::Labels,
                MetadataChange::Milestone { .. } => Field::Milestone,
                MetadataChange::AddToProject { .. } | MetadataChange::RemoveFromProject { .. } => {
                    Field::Projects
                }
                MetadataChange::ProjectStatus { .. } => Field::Status,
            },
        }
    }

    /// The project item that this edit changes or removes.
    pub fn item(&self) -> Option<&str> {
        match &self.edit {
            Edit::Sidebar(
                MetadataChange::RemoveFromProject { item, .. }
                | MetadataChange::ProjectStatus { item, .. },
            ) => Some(item),
            _ => None,
        }
    }

    pub(super) fn operation(&self) -> (&'static str, Value, &'static str) {
        match &self.edit {
            Edit::Title {
                title,
                body,
                expected_title,
            } => (
                "updateText",
                json!({"title":title,"body":body,"expectedTitle":expected_title,"expectedBody":body}),
                "text",
            ),
            Edit::RequestReviewers(users) => {
                ("requestReviewers", json!({"userIDs":users}), "reviewers")
            }
            Edit::Sidebar(change) => change.operation(),
        }
    }

    /// The read that shows whether a lost write reached GitHub.
    pub(super) fn confirmation(&self) -> (&'static str, Value, &'static str) {
        let read = match (&self.edit, self.field()) {
            (Edit::Sidebar(_), Field::Reviewers) => "reviewRequests",
            (_, Field::Projects | Field::Status) => "projectItems",
            _ => "summary",
        };
        (read, json!({}), read)
    }

    /// Reads the write receipt, or the read that confirms a lost response. GitHub can
    /// replace a requested team with its members, so a team does not need to be there.
    pub(super) fn outcome(&self, value: Value) -> Option<MetadataReceipt> {
        self.receipt(value).filter(|receipt| self.applied(receipt))
    }

    /// Whether GitHub answered with a readable value that lacks this change.
    pub(super) fn left_unchanged(&self, value: &Value) -> bool {
        if let Edit::Title { expected_title, .. } = &self.edit {
            return value["title"] == expected_title.as_str();
        }
        self.receipt(value.clone())
            .is_some_and(|receipt| !self.applied(&receipt) && self.shows_teams(&receipt))
    }

    /// Whether a read after a lost response shows this change. A missing team proves
    /// nothing: GitHub can have replaced it, or the write can have failed.
    pub(super) fn observed(&self, value: Value) -> Option<MetadataReceipt> {
        self.outcome(value)
            .filter(|receipt| self.shows_teams(receipt))
    }

    /// Whether every team that this edit requests is among the review requests.
    fn shows_teams(&self, receipt: &MetadataReceipt) -> bool {
        match (&self.edit, receipt) {
            (
                Edit::Sidebar(MetadataChange::Reviewers { add_teams, .. }),
                MetadataReceipt::Reviewers(update),
            ) => add_teams
                .iter()
                .all(|id| requests(&update.review_requests, id)),
            _ => true,
        }
    }

    fn receipt(&self, value: Value) -> Option<MetadataReceipt> {
        let (id, receipt) = match self.field() {
            Field::Title => {
                let text: TitleReceipt = serde_json::from_value(value).ok()?;
                (text.id.clone(), MetadataReceipt::Title(text))
            }
            Field::Reviewers => {
                let requests: ReviewRequests = serde_json::from_value(value).ok()?;
                (requests.id.clone(), MetadataReceipt::Reviewers(requests))
            }
            Field::Assignees | Field::Labels | Field::Milestone => {
                let values: Metadata = serde_json::from_value(value).ok()?;
                (values.id.clone(), MetadataReceipt::Values(values))
            }
            Field::Projects | Field::Status => {
                return self.project_update(value).map(MetadataReceipt::Project);
            }
        };
        (id == self.pull_request).then_some(receipt)
    }

    /// A write answers with one item. The confirming read answers with all of them.
    fn project_update(&self, value: Value) -> Option<ProjectUpdate> {
        if value.get("nodes").is_none() {
            let update: ProjectUpdate = serde_json::from_value(value).ok()?;
            return (update.project_id == self.project()?).then_some(update);
        }
        let page: Page<ProjectItem> = serde_json::from_value(value).ok()?;
        let item = page
            .nodes
            .into_iter()
            .find(|item| match (self.item(), self.project()) {
                (Some(id), _) => item.id == id,
                (None, project) => Some(item.project.id.as_str()) == project,
            });
        // A missing item can be on a page that this read does not have.
        (item.is_some() || !page.page_info.has_next_page).then(|| {
            Some(ProjectUpdate {
                project_id: self.project()?.to_owned(),
                item,
            })
        })?
    }

    fn project(&self) -> Option<&str> {
        match &self.edit {
            Edit::Sidebar(
                MetadataChange::AddToProject { project }
                | MetadataChange::RemoveFromProject { project, .. }
                | MetadataChange::ProjectStatus { project, .. },
            ) => Some(project),
            _ => None,
        }
    }

    fn applied(&self, receipt: &MetadataReceipt) -> bool {
        fn same<'a>(actual: impl Iterator<Item = &'a String>, wanted: &'a [String]) -> bool {
            actual.collect::<BTreeSet<_>>() == wanted.iter().collect()
        }
        match (&self.edit, receipt) {
            (Edit::Title { title, .. }, MetadataReceipt::Title(text)) => &text.title == title,
            (Edit::RequestReviewers(users), MetadataReceipt::Reviewers(update)) => {
                users.iter().all(|id| requests(&update.review_requests, id))
            }
            (Edit::Sidebar(change), receipt) => match (change, receipt) {
                (
                    MetadataChange::Reviewers {
                        add_users, remove, ..
                    },
                    MetadataReceipt::Reviewers(update),
                ) => {
                    let page = &update.review_requests;
                    add_users.iter().all(|id| requests(page, id))
                        && !remove.iter().any(|id| requests(page, id))
                }
                (MetadataChange::Assignees { ids, .. }, MetadataReceipt::Values(values)) => {
                    same(values.assignees.nodes.iter().map(|person| &person.id), ids)
                }
                (MetadataChange::Labels { ids, .. }, MetadataReceipt::Values(values)) => {
                    same(values.labels.nodes.iter().map(|label| &label.id), ids)
                }
                (MetadataChange::Milestone { id, .. }, MetadataReceipt::Values(values)) => {
                    values.milestone.as_ref().map(|milestone| &milestone.id) == id.as_ref()
                }
                (MetadataChange::AddToProject { .. }, MetadataReceipt::Project(update)) => {
                    update.item.is_some()
                }
                (MetadataChange::RemoveFromProject { .. }, MetadataReceipt::Project(update)) => {
                    update.item.is_none()
                }
                (
                    MetadataChange::ProjectStatus { option, .. },
                    MetadataReceipt::Project(update),
                ) => update
                    .item
                    .as_ref()
                    .is_some_and(|item| item.status_option() == option.as_deref()),
                _ => false,
            },
            _ => false,
        }
    }
}

fn requests(page: &Page<ReviewRequest>, id: &str) -> bool {
    page.nodes.iter().any(|request| {
        request
            .requested_reviewer
            .as_ref()
            .is_some_and(|reviewer| reviewer.id.as_deref() == Some(id))
    })
}
