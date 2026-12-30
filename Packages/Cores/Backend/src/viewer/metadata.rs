//! Reviewers, assignees, labels, milestone, linked issues and projects of one pull request.

use super::{Page, ReviewRequest, Summary};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// An assignee, or a candidate from the `reviewers` search.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Label {
    pub id: String,
    pub name: String,
    /// Six hexadecimal RGB digits, as GitHub reports them.
    pub color: String,
    pub description: Option<String>,
}

impl Label {
    /// 24-bit RGB, as dashboard labels use.
    pub fn rgb(&self) -> Option<u32> {
        (self.color.len() == 6)
            .then(|| u32::from_str_radix(&self.color, 16).ok())
            .flatten()
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Milestone {
    pub id: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    /// Seconds since 2001-01-01 UTC, like every other date on this wire.
    pub due_on: Option<f64>,
    /// From 0 to 100.
    pub progress_percentage: f64,
}

/// An issue that merging this pull request closes.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct LinkedIssue {
    pub id: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    /// `OPEN` or `CLOSED`.
    pub state: String,
}

/// A team candidate. GitHub refuses a team without access to the repository.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub avatar_url: Option<String>,
    pub url: Option<String>,
}

/// The current review requests, with team details.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequests {
    pub id: String,
    pub review_requests: Page<ReviewRequest>,
}

/// The number of timeline entries of one category.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineCount {
    pub filtered_count: usize,
}

/// The editable metadata after a confirmed write.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Metadata {
    pub id: String,
    pub assignees: Page<Person>,
    pub labels: Page<Label>,
    pub milestone: Option<Milestone>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    pub url: String,
    pub closed: bool,
    pub viewer_can_update: bool,
    /// The single-select field named Status. Absent when the project has none.
    #[serde(rename = "field")]
    pub status: Option<StatusField>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct StatusField {
    pub id: String,
    pub options: Vec<StatusOption>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct StatusOption {
    pub id: String,
    pub name: String,
    /// GitHub's colour name, such as `GREEN`.
    pub color: String,
    pub description: String,
}

/// This pull request's entry in one project.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectItem {
    pub id: String,
    pub is_archived: bool,
    pub project: Project,
    #[serde(rename = "fieldValueByName")]
    value: Option<StatusValue>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct StatusValue {
    option_id: Option<String>,
}

impl ProjectItem {
    pub fn status_option(&self) -> Option<&str> {
        self.value.as_ref()?.option_id.as_deref()
    }

    /// Whether the viewer may change this item's Status. Archived items are read-only.
    pub fn can_set_status(&self) -> bool {
        self.project.viewer_can_update && !self.is_archived && self.project.status.is_some()
    }
}

/// A confirmed project write. A removed item is absent.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ProjectUpdate {
    #[serde(rename = "projectID")]
    pub project_id: String,
    pub item: Option<ProjectItem>,
}

impl Summary {
    /// GitHub makes an archived pull request, and all of an archived repository, read-only.
    pub fn is_read_only(&self) -> bool {
        let repository = self.repository.as_ref();
        self.is_archived == Some(true)
            || repository.is_some_and(|repository| repository.is_archived == Some(true))
    }

    pub fn can_assign(&self) -> bool {
        self.viewer_can_assign == Some(true) && !self.is_read_only()
    }

    pub fn can_label(&self) -> bool {
        self.viewer_can_label == Some(true) && !self.is_read_only()
    }

    /// GitHub gives no per-viewer flag for milestones or review requests. Its
    /// role table grants both from Triage up.
    pub fn can_set_milestone(&self) -> bool {
        let permission = self
            .repository
            .as_ref()
            .and_then(|repository| repository.viewer_permission.as_deref());
        !self.is_read_only()
            && matches!(
                permission,
                Some("TRIAGE" | "MODERATE" | "WRITE" | "MAINTAIN" | "ADMIN")
            )
    }

    pub fn can_request_reviewers(&self) -> bool {
        self.can_set_milestone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProjectSource {
    Repository,
    Owner,
}

/// A read for the sidebar or one of its pickers. A search takes the cursor of
/// its own preceding page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetadataRead<'a> {
    AssignableUsers {
        query: &'a str,
        after: Option<&'a str>,
    },
    Labels {
        query: &'a str,
        after: Option<&'a str>,
    },
    /// Open milestones, the earliest due date first.
    Milestones {
        query: &'a str,
        after: Option<&'a str>,
    },
    /// Open projects the viewer can change.
    Projects {
        source: ProjectSource,
        query: &'a str,
        after: Option<&'a str>,
    },
    /// This pull request's project items.
    ProjectItems,
    /// Teams of the organization that owns the repository. Empty for a user.
    Teams {
        query: &'a str,
        after: Option<&'a str>,
    },
    /// The review requests of the summary with team details.
    ReviewRequests,
}

impl MetadataRead<'_> {
    /// The operation, its arguments and the tag of its reply.
    pub fn operation(self) -> (&'static str, Value, &'static str) {
        match self {
            Self::AssignableUsers { query, after } => (
                "reviewers",
                json!({"query":query,"after":after}),
                "reviewers",
            ),
            Self::Labels { query, after } => {
                ("labels", json!({"query":query,"after":after}), "labels")
            }
            Self::Milestones { query, after } => (
                "milestones",
                json!({"query":query,"after":after}),
                "milestones",
            ),
            Self::Projects {
                source,
                query,
                after,
            } => (
                "projects",
                json!({"source":source,"query":query,"after":after}),
                "projects",
            ),
            Self::ProjectItems => ("projectItems", json!({}), "projectItems"),
            Self::Teams { query, after } => {
                ("teams", json!({"query":query,"after":after}), "teams")
            }
            Self::ReviewRequests => ("reviewRequests", json!({}), "reviewRequests"),
        }
    }
}

/// One metadata write. `expected` is what the user saw. The backend refuses the
/// write when GitHub's current value matches neither it nor the requested value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MetadataChange {
    /// Adds and removes review requests. The backend applies both to GitHub's
    /// current requests, so this keeps a request the user has not seen.
    Reviewers {
        add_users: Vec<String>,
        add_teams: Vec<String>,
        /// User, bot or team IDs.
        remove: Vec<String>,
    },
    /// Replaces all assignees. GitHub allows ten.
    Assignees {
        ids: Vec<String>,
        expected: Vec<String>,
    },
    /// Replaces all labels.
    Labels {
        ids: Vec<String>,
        expected: Vec<String>,
    },
    /// Sets the milestone, or clears it with no `id`.
    Milestone {
        id: Option<String>,
        expected: Option<String>,
    },
    AddToProject {
        project: String,
    },
    RemoveFromProject {
        project: String,
        item: String,
    },
    /// Sets the project Status, or clears it with no `option`.
    ProjectStatus {
        project: String,
        item: String,
        option: Option<String>,
        expected: Option<String>,
    },
}

impl MetadataChange {
    /// The operation, its arguments and the tag of its reply.
    pub fn operation(&self) -> (&'static str, Value, &'static str) {
        match self {
            Self::Reviewers {
                add_users,
                add_teams,
                remove,
            } => (
                "updateReviewers",
                json!({"addUserIDs":add_users,"addTeamIDs":add_teams,"removeIDs":remove}),
                "reviewers",
            ),
            Self::Assignees { ids, expected } => (
                "setAssignees",
                json!({"ids":ids,"expected":expected}),
                "metadata",
            ),
            Self::Labels { ids, expected } => (
                "setLabels",
                json!({"ids":ids,"expected":expected}),
                "metadata",
            ),
            Self::Milestone { id, expected } => (
                "setMilestone",
                json!({"id":id,"expected":expected}),
                "metadata",
            ),
            Self::AddToProject { project } => (
                "addProjectItem",
                json!({"projectID":project}),
                "projectItem",
            ),
            Self::RemoveFromProject { project, item } => (
                "removeProjectItem",
                json!({"projectID":project,"itemID":item}),
                "projectItem",
            ),
            Self::ProjectStatus {
                project,
                item,
                option,
                expected,
            } => (
                "setProjectStatus",
                json!({"projectID":project,"itemID":item,"optionID":option,"expected":expected}),
                "projectItem",
            ),
        }
    }
}

/// A GitHub token scope that one part of the metadata needs.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MissingScope {
    /// Reading or changing projects.
    Project,
    /// Reading or changing review requests with team details.
    ReadOrg,
}

impl MissingScope {
    /// The scope that wire details of a failed read or write report as missing.
    /// The rest of the pull request stays usable.
    pub fn from_details(details: Option<&Value>) -> Option<Self> {
        Self::from_viewer(details?.pointer("/backend/_0/viewer/_0")?)
    }

    pub(super) fn from_viewer(failure: &Value) -> Option<Self> {
        Self::deserialize(failure.pointer("/scopeMissing/_0")?).ok()
    }

    pub fn command(self) -> &'static str {
        match self {
            // Only macOS changes projects. The other viewers read them.
            Self::Project if cfg!(target_os = "macos") => "gh auth refresh -s project",
            Self::Project => "gh auth refresh -s read:project",
            Self::ReadOrg => "gh auth refresh -s read:org",
        }
    }

    pub fn message(self) -> &'static str {
        macro_rules! message {
            ($missing:literal, $command:literal, $terminal:literal) => {
                concat!(
                    "GitHub CLI cannot ",
                    $missing,
                    " yet. Run ",
                    $command,
                    " in ",
                    $terminal,
                    ", then reconnect GitHub CLI in Settings → GitHub."
                )
            };
        }
        let mac = cfg!(target_os = "macos");
        match self {
            Self::Project if mac => {
                message!("use projects", "gh auth refresh -s project", "Terminal")
            }
            Self::Project => {
                message!(
                    "use projects",
                    "gh auth refresh -s read:project",
                    "a terminal"
                )
            }
            Self::ReadOrg if mac => {
                message!("read teams", "gh auth refresh -s read:org", "Terminal")
            }
            Self::ReadOrg => {
                message!("read teams", "gh auth refresh -s read:org", "a terminal")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_replies_decode_from_the_signed_wire() {
        let metadata: Metadata = serde_json::from_value(json!({
            "id":"PR_1",
            "assignees":{"nodes":[{"id":"U1","login":"octo"}],"pageInfo":{"hasNextPage":false}},
            "labels":{"nodes":[{"id":"L1","name":"bug","color":"d73a4a"}],"pageInfo":{"hasNextPage":false}},
            "milestone":{"id":"M1","number":4,"title":"Next","url":"https://example.test/4",
                "dueOn":819_126_000.0,"progressPercentage":92.5}
        }))
        .unwrap();
        assert_eq!(metadata.labels.nodes[0].rgb(), Some(0xd73a4a));
        assert_eq!(metadata.milestone.unwrap().progress_percentage, 92.5);

        let update: ProjectUpdate = serde_json::from_value(json!({
            "projectID":"P1",
            "item":{"id":"I1","isArchived":false,"fieldValueByName":{"optionId":"done"},
                "project":{"id":"P1","title":"Roadmap","url":"https://example.test/p","closed":false,
                    "viewerCanUpdate":true,"field":{"id":"F1","options":[
                        {"id":"done","name":"Done","color":"GREEN","description":""}]}}}
        }))
        .unwrap();
        let item = update.item.unwrap();
        assert_eq!(item.status_option(), Some("done"));
        assert!(item.can_set_status());
        let removed: ProjectUpdate = serde_json::from_value(json!({"projectID":"P1"})).unwrap();
        assert_eq!(removed.item, None);
    }

    #[test]
    fn the_message_of_a_scope_names_its_command() {
        for scope in [MissingScope::Project, MissingScope::ReadOrg] {
            assert!(
                scope
                    .message()
                    .contains(&format!("Run {} in ", scope.command()))
            );
        }
    }

    #[test]
    fn a_missing_scope_is_distinct_from_other_failures() {
        let details = |failure: Value| json!({"backend":{"_0":{"viewer":{"_0":failure}}}});
        let project = details(json!({"scopeMissing":{"_0":"project"}}));
        assert_eq!(
            MissingScope::from_details(Some(&project)),
            Some(MissingScope::Project)
        );
        let teams = details(json!({"scopeMissing":{"_0":"readOrg"}}));
        assert_eq!(
            MissingScope::from_details(Some(&teams)),
            Some(MissingScope::ReadOrg)
        );
        let denied = details(json!({"gitHub":{"_0":{"graphQLRejected":{}}}}));
        assert_eq!(MissingScope::from_details(Some(&denied)), None);
        assert_eq!(MissingScope::from_details(None), None);
    }
}
