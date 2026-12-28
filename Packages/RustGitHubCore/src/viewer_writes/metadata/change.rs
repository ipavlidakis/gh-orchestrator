//! What each change compares, requires and sends.

mod projects;

use super::{MetadataFailure, MetadataUpdate};
use crate::dashboard::DashboardAddress;
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string, append_value};
use crate::reads::ReadRequest;
use crate::viewer::{
    REVIEW_REQUEST_FIELDS, ViewerConnection, ViewerEndpoints, ViewerReadError, ViewerReviewRequest,
    ViewerScope, decode_item, decode_items, decode_metadata, decode_project,
    decode_requests, field, graphql_data, merge_repository, metadata_fields, object, optional,
    project_item_fields, pull_request_node, scoped_data, string,
};
use crate::viewer_writes::{graphql_body, is_blank};
use std::collections::BTreeSet;

/// GitHub's limit for one pull request.
const MAX_ASSIGNEES: usize = 10;

macro_rules! permission_fields {
    () => {
        "id isArchived repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }\n"
    };
}

/// A change to one part of the metadata. `expected` is the value the user saw.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetadataChange {
    /// A difference to GitHub's current requests, so a stale client cannot drop
    /// a request that someone else added.
    Reviewers {
        add_users: Vec<String>,
        add_teams: Vec<String>,
        /// User, bot or team IDs.
        remove: Vec<String>,
    },
    Assignees {
        ids: Vec<String>,
        expected: Vec<String>,
    },
    Labels {
        ids: Vec<String>,
        expected: Vec<String>,
    },
    Milestone {
        id: Option<String>,
        expected: Option<String>,
    },
    AddProject {
        project: String,
    },
    RemoveProject {
        project: String,
        item: String,
    },
    ProjectStatus {
        project: String,
        item: String,
        option: Option<String>,
        expected: Option<String>,
    },
}

pub(super) enum Plan {
    Applied(MetadataUpdate),
    Send { node_id: String, body: String },
}

impl MetadataChange {
    pub(super) fn is_valid(&self) -> bool {
        match self {
            Self::Reviewers {
                add_users,
                add_teams,
                remove,
            } => {
                let all = || add_users.iter().chain(add_teams).chain(remove);
                all().next().is_some() && are_distinct(all())
            }
            Self::Assignees { ids, .. } => ids.len() <= MAX_ASSIGNEES && are_distinct(ids),
            Self::Labels { ids, .. } => are_distinct(ids),
            Self::Milestone { id, .. } => id.as_deref().is_none_or(|id| !is_blank(id)),
            Self::AddProject { project } => !is_blank(project),
            Self::RemoveProject { project, item } => !is_blank(project) && !is_blank(item),
            Self::ProjectStatus {
                project,
                item,
                option,
                ..
            } => are_distinct([project, item].into_iter().chain(option)),
        }
    }

    /// The scope that this part needs beyond ordinary repository access.
    pub(super) fn scope(&self) -> Option<ViewerScope> {
        match self {
            Self::Reviewers { .. } => Some(ViewerScope::ReadOrg),
            Self::Assignees { .. } | Self::Labels { .. } | Self::Milestone { .. } => None,
            Self::AddProject { .. } | Self::RemoveProject { .. } | Self::ProjectStatus { .. } => {
                Some(ViewerScope::Project)
            }
        }
    }

    fn project(&self) -> Option<&str> {
        match self {
            Self::AddProject { project }
            | Self::RemoveProject { project, .. }
            | Self::ProjectStatus { project, .. } => Some(project),
            _ => None,
        }
    }

    pub(super) fn operation(&self) -> &'static str {
        match self {
            Self::Reviewers { .. } => "updatePullRequestReviewers",
            Self::Assignees { .. } => "setPullRequestAssignees",
            Self::Labels { .. } => "setPullRequestLabels",
            Self::Milestone { .. } => "setPullRequestMilestone",
            Self::AddProject { .. } => "addPullRequestToProject",
            Self::RemoveProject { .. } => "removePullRequestFromProject",
            Self::ProjectStatus { .. } => "setPullRequestProjectStatus",
        }
    }

    pub(super) fn read_request(
        &self,
        endpoints: &ViewerEndpoints,
        address: &DashboardAddress,
    ) -> ReadRequest {
        if let Some(project) = self.project() {
            let operation = "pullRequestProjectPreflight";
            return endpoints.graphql_with_cursor(operation, projects::PROJECT_READ, None, |body| {
                body.push_str("\"name\":");
                append_json_string(body, &address.repository);
                body.push_str(&format!(",\"number\":{},\"owner\":", address.number));
                append_json_string(body, &address.owner);
                body.push_str(",\"project\":");
                append_json_string(body, project);
            });
        }
        let (operation, fields) = if matches!(self, Self::Reviewers { .. }) {
            (
                "pullRequestReviewersPreflight",
                [permission_fields!(), REVIEW_REQUEST_FIELDS].concat(),
            )
        } else {
            (
                "pullRequestMetadataPreflight",
                concat!(
                    permission_fields!(),
                    "viewerCanAssign viewerCanLabel\n",
                    metadata_fields!()
                )
                .into(),
            )
        };
        endpoints.graphql(address, None, operation, &fields)
    }

    /// Decodes a fresh read and decides whether this change still has to be sent.
    pub(super) fn plan(
        &self,
        bytes: &[u8],
        fields: &impl DetailFields,
    ) -> Result<Plan, MetadataFailure> {
        self.read(bytes, |data| {
            let pr = pull_request_node(data)?;
            Ok(match self {
                Self::Reviewers { .. } => self.plan_reviewers(pr, fields)?,
                Self::Assignees { .. } | Self::Labels { .. } | Self::Milestone { .. } => {
                    self.plan_metadata(pr, fields)?
                }
                Self::AddProject { .. }
                | Self::RemoveProject { .. }
                | Self::ProjectStatus { .. } => self.plan_project(pr, data, fields)?,
            })
        })
        .map_err(MetadataFailure::Read)?
    }

    fn read<T>(
        &self,
        bytes: &[u8],
        decode: impl FnOnce(&Value) -> Result<T, ViewerReadError>,
    ) -> Result<T, ViewerReadError> {
        match self.scope() {
            Some(scope) => scoped_data(bytes, scope, decode),
            None => graphql_data(bytes, decode),
        }
    }

    fn plan_metadata(
        &self,
        pr: &Value,
        fields: &impl DetailFields,
    ) -> Result<Result<Plan, MetadataFailure>, ViewerReadError> {
        let current = Metadata::decode(pr, fields)?;
        if current.has(self) {
            return Ok(Ok(Plan::Applied(update(pr))));
        }
        let permitted = can_triage(pr)?;
        let metadata = decode_metadata(pr, fields)?;
        let (is_expected, permitted, mutation, input, name) = match self {
            Self::Assignees { ids, expected } => (
                current.assignees == set(expected),
                metadata.viewer_can_assign == Some(true) && is_active(pr),
                "ReplaceActorsForAssignable",
                format!("\"actorIds\":{}", list(ids)),
                "assignableId",
            ),
            Self::Labels { ids, expected } => (
                current.labels == set(expected),
                metadata.viewer_can_label == Some(true) && is_active(pr),
                "UpdatePullRequest",
                format!("\"labelIds\":{}", list(ids)),
                "pullRequestId",
            ),
            Self::Milestone { id, expected } => (
                current.milestone == *expected,
                permitted,
                "UpdatePullRequest",
                format!("\"milestoneId\":{}", nullable(id.as_deref())),
                "pullRequestId",
            ),
            _ => unreachable!(),
        };
        if !current.is_complete {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        if !is_expected {
            return Ok(Err(MetadataFailure::Stale));
        }
        if !permitted {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        let payload = if mutation == "UpdatePullRequest" {
            concat!("pullRequest { id\n", metadata_fields!(), " }")
        } else {
            concat!(
                "pullRequest: assignable { ... on PullRequest { id\n",
                metadata_fields!(),
                " } }"
            )
        };
        let input = format!("{input},\"{name}\":{}", quoted(&current.id));
        Ok(Ok(Plan::Send {
            body: mutation_body("PRMetadata", mutation, payload, &input),
            node_id: current.id,
        }))
    }

    fn plan_reviewers(
        &self,
        pr: &Value,
        fields: &impl DetailFields,
    ) -> Result<Result<Plan, MetadataFailure>, ViewerReadError> {
        let Self::Reviewers {
            add_users,
            add_teams,
            remove,
        } = self
        else {
            unreachable!()
        };
        let current = decode_requests(pr, fields)?;
        let requests = &current.review_requests;
        if requests.page_info.has_next_page {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        if self.has_requests(requests, true) {
            return Ok(Ok(Plan::Applied(update(pr))));
        }
        if !can_triage(pr)? {
            return Ok(Err(MetadataFailure::Unavailable));
        }
        let requested: BTreeSet<_> = requests.nodes.iter().filter_map(reviewer_id).collect();
        let missing = |ids: &[String]| -> Vec<String> {
            let missing = ids.iter().filter(|id| !requested.contains(id.as_str()));
            missing.cloned().collect()
        };
        let (mut users, mut teams) = (missing(add_users), missing(add_teams));
        let mut bots = Vec::new();
        let replaces = remove.iter().any(|id| requested.contains(id.as_str()));
        if replaces {
            // Removal only exists as a replacement of the whole set, so every
            // request that stays has to be named again.
            for (request, node) in requests.nodes.iter().zip(request_nodes(pr)) {
                let kind = node.get("__typename").and_then(Value::as_str);
                let Some(id) = reviewer_id(request) else {
                    return Ok(Err(MetadataFailure::Unavailable));
                };
                if remove.iter().any(|removed| removed == id) {
                    continue;
                }
                match kind {
                    Some("User") => users.push(id.into()),
                    Some("Team") => teams.push(id.into()),
                    Some("Bot") => bots.push(id.into()),
                    _ => return Ok(Err(MetadataFailure::Unavailable)),
                }
            }
        }
        let input = format!(
            "\"botIds\":{},\"pullRequestId\":{},\"teamIds\":{},\"union\":{},\"userIds\":{}",
            list(&bots),
            quoted(&current.id),
            list(&teams),
            !replaces,
            list(&users),
        );
        let payload = format!("pullRequest {{ {REVIEW_REQUEST_FIELDS} }}");
        Ok(Ok(Plan::Send {
            body: mutation_body("PRUpdateReviewers", "RequestReviews", &payload, &input),
            node_id: current.id,
        }))
    }

    /// The confirmed value from the mutation's own payload.
    pub(super) fn acknowledged(
        &self,
        node_id: &str,
        action: &Value,
        fields: &impl DetailFields,
    ) -> Option<MetadataUpdate> {
        match self {
            Self::RemoveProject { item, .. } => (action.get("deletedItemId")?.as_str()? == item)
                .then(|| self.project_update(None)),
            Self::AddProject { .. } | Self::ProjectStatus { .. } => {
                let node = action.get("item")?;
                let item = decode_item(node, fields).ok()?;
                self.confirms_item(&item)
                    .then(|| self.project_update(Some(node)))
            }
            _ => self.confirms_node(node_id, action.get("pullRequest")?, fields, false),
        }
    }

    /// The confirmed value from a fresh read after an ambiguous reply.
    pub(super) fn observed(
        &self,
        node_id: &str,
        bytes: &[u8],
        fields: &impl DetailFields,
    ) -> Option<MetadataUpdate> {
        self.read(bytes, |data| {
            let pr = pull_request_node(data)?;
            if self.project().is_none() {
                return Ok(self.confirms_node(node_id, pr, fields, true));
            }
            let is_same = pr.get("id").and_then(Value::as_str) == Some(node_id);
            let items = decode_items(pr, fields)?;
            Ok(self.project_state(&items, pr).filter(|_| is_same))
        })
        .ok()
        .flatten()
    }

    fn confirms_node(
        &self,
        node_id: &str,
        pr: &Value,
        fields: &impl DetailFields,
        needs_teams: bool,
    ) -> Option<MetadataUpdate> {
        let confirmed = if matches!(self, Self::Reviewers { .. }) {
            let current = decode_requests(pr, fields).ok()?;
            let requests = &current.review_requests;
            current.id == node_id
                && !requests.page_info.has_next_page
                && self.has_requests(requests, needs_teams)
        } else {
            let current = Metadata::decode(pr, fields).ok()?;
            current.id == node_id && current.has(self)
        };
        confirmed.then(|| update(pr))
    }

    /// Whether the requests show this change. A team's code review assignment can
    /// replace the team with members at once, so a clean reply does not need teams.
    fn has_requests(
        &self,
        requests: &ViewerConnection<ViewerReviewRequest>,
        needs_teams: bool,
    ) -> bool {
        let Self::Reviewers {
            add_users,
            add_teams,
            remove,
        } = self
        else {
            return false;
        };
        let requested: BTreeSet<_> = requests.nodes.iter().filter_map(reviewer_id).collect();
        let has = |id: &String| requested.contains(id.as_str());
        add_users.iter().all(has)
            && (!needs_teams || add_teams.iter().all(has))
            && !remove.iter().any(has)
    }

}

struct Metadata {
    id: String,
    assignees: BTreeSet<String>,
    labels: BTreeSet<String>,
    milestone: Option<String>,
    is_complete: bool,
}

impl Metadata {
    fn decode(pr: &Value, fields: &impl DetailFields) -> Result<Self, ViewerReadError> {
        let id = field(pr, "id", string)?;
        let metadata = decode_metadata(pr, fields)?;
        let missing = ViewerReadError::InvalidField;
        let assignees = metadata.assignees.ok_or(missing("assignees"))?;
        let labels = metadata.labels.ok_or(missing("labels"))?;
        Ok(Self {
            id,
            is_complete: !assignees.page_info.has_next_page && !labels.page_info.has_next_page,
            assignees: assignees.nodes.into_iter().map(|user| user.id).collect(),
            labels: labels.nodes.into_iter().map(|label| label.id).collect(),
            milestone: metadata.milestone.map(|milestone| milestone.id),
        })
    }

    fn has(&self, change: &MetadataChange) -> bool {
        self.is_complete
            && match change {
                MetadataChange::Assignees { ids, .. } => self.assignees == set(ids),
                MetadataChange::Labels { ids, .. } => self.labels == set(ids),
                MetadataChange::Milestone { id, .. } => self.milestone == *id,
                _ => false,
            }
    }
}

fn is_active(pr: &Value) -> bool {
    pr.get("isArchived").and_then(Value::as_bool) == Some(false)
}

fn can_triage(pr: &Value) -> Result<bool, ViewerReadError> {
    let repository = merge_repository(pr)?;
    Ok(is_active(pr) && repository.is_some_and(|repository| repository.can_triage()))
}

fn reviewer_id(request: &ViewerReviewRequest) -> Option<&str> {
    let team = request.team.as_ref().map(|team| team.id.as_str());
    team.or_else(|| Some(request.requested_reviewer.as_ref()?.id.as_str()))
}

fn request_nodes(pr: &Value) -> impl Iterator<Item = &Value> {
    let requests = pr.get("reviewRequests").and_then(|value| value.get("nodes"));
    let nodes = requests.and_then(Value::as_array).unwrap_or_default();
    let nodes = nodes.iter().filter(|node| !node.is_null());
    nodes.map(|node| node.get("requestedReviewer").unwrap_or(&Value::Null))
}

fn set(ids: &[String]) -> BTreeSet<String> {
    ids.iter().cloned().collect()
}

fn are_distinct<'a>(ids: impl IntoIterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| !is_blank(id) && seen.insert(id))
}

fn update(node: &Value) -> MetadataUpdate {
    let mut json = String::new();
    append_value(&mut json, node);
    MetadataUpdate(json)
}

fn quoted(value: &str) -> String {
    let mut json = String::new();
    append_json_string(&mut json, value);
    json
}

fn nullable(value: Option<&str>) -> String {
    value.map_or("null".into(), quoted)
}

fn list(ids: &[String]) -> String {
    let ids: Vec<_> = ids.iter().map(|id| quoted(id)).collect();
    format!("[{}]", ids.join(","))
}

/// `mutation` is the input type's name without its suffix.
fn mutation_body(name: &str, mutation: &str, payload: &str, input: &str) -> String {
    let field = format!("{}{}", mutation[..1].to_lowercase(), &mutation[1..]);
    let query = format!(
        "mutation {name}($input: {mutation}Input!) {{\n  action: {field}(input: $input) {{ {payload} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str(&format!("\"input\":{{{input}}}}}}}"));
    body
}
