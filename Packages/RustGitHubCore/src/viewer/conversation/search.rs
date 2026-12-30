use super::projects::decode_project;
use super::summary::decode_reviewer;
use super::{ViewerConnection, ViewerConversationResult, ViewerTeam, connection, metadata};
use crate::dashboard::DashboardAddress;
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::ReadRequest;
use crate::viewer::http::{
    field, graphql_data, object, optional, repository_node, scoped_data, string,
};
use crate::viewer::{ViewerEndpoints, ViewerReadError, ViewerScope};

const REVIEWERS: &str =
    "query PRReviewers($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    assignableUsers(first: 30, query: $query, after: $after) {
      nodes { id login name avatarUrl(size: 56) url } pageInfo { hasNextPage endCursor }
    }
  }
}";
const LABELS: &str =
    "query PRLabels($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    labels(first: 50, query: $query, after: $after, orderBy: {field: NAME, direction: ASC}) {
      nodes { id name color description } pageInfo { hasNextPage endCursor }
    }
  }
}";
const MILESTONES: &str =
    "query PRMilestones($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    milestones(first: 50, states: [OPEN], query: $query, after: $after, orderBy: {field: DUE_DATE, direction: ASC}) {
      nodes { id number title url dueOn progressPercentage } pageInfo { hasNextPage endCursor }
    }
  }
}";
const REPOSITORY_PROJECTS: &str =
    "query PRProjects($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    projectsV2(first: 50, query: $query, after: $after, minPermissionLevel: WRITE, orderBy: {field: TITLE, direction: ASC}) {
      nodes { id title url closed viewerCanUpdate } pageInfo { hasNextPage endCursor }
    }
  }
}";
const OWNER_PROJECTS: &str =
    "query PROwnerProjects($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) { owner { ... on ProjectV2Owner {
    projectsV2(first: 50, query: $query, after: $after, minPermissionLevel: WRITE, orderBy: {field: TITLE, direction: ASC}) {
      nodes { id title url closed viewerCanUpdate } pageInfo { hasNextPage endCursor }
    }
  } } }
}";
const TEAMS: &str =
    "query PRTeams($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) { owner { ... on Organization {
    teams(first: 50, query: $query, after: $after) {
      nodes { id name slug avatarUrl(size: 56) url } pageInfo { hasNextPage endCursor }
    }
  } } }
}";

/// The candidates for one kind of metadata. Each kind has its own cursor.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ViewerSearch {
    /// Users that can be assigned or asked for a review.
    Reviewers,
    Labels,
    /// Open milestones.
    Milestones,
    /// Open projects linked to the repository that the viewer can change.
    RepositoryProjects,
    /// Open projects of the repository's owner that the viewer can change.
    OwnerProjects,
    /// Teams of the organization that owns the repository. Empty for a user.
    Teams,
}

pub(super) struct Search {
    pub query: String,
    pub next: Option<String>,
}

pub(super) fn request(
    endpoints: &ViewerEndpoints,
    address: &DashboardAddress,
    kind: ViewerSearch,
    query: &str,
    after: Option<&str>,
) -> ReadRequest {
    let (operation, document) = match kind {
        ViewerSearch::Reviewers => ("findPullRequestReviewers", REVIEWERS),
        ViewerSearch::Labels => ("findPullRequestLabels", LABELS),
        ViewerSearch::Milestones => ("findPullRequestMilestones", MILESTONES),
        ViewerSearch::RepositoryProjects => ("findPullRequestProjects", REPOSITORY_PROJECTS),
        ViewerSearch::OwnerProjects => ("findPullRequestOwnerProjects", OWNER_PROJECTS),
        ViewerSearch::Teams => ("findPullRequestTeams", TEAMS),
    };
    endpoints.graphql_with_cursor(operation, document, after, |body| {
        body.push_str("\"name\":");
        append_json_string(body, &address.repository);
        body.push_str(",\"owner\":");
        append_json_string(body, &address.owner);
        body.push_str(",\"query\":");
        match kind {
            // Project search takes the open filter as a query term.
            ViewerSearch::RepositoryProjects | ViewerSearch::OwnerProjects => {
                append_json_string(body, format!("is:open {query}").trim_end());
            }
            _ => append_json_string(body, query),
        }
    })
}

pub(super) fn decode(
    kind: ViewerSearch,
    bytes: &[u8],
    fields: &impl DetailFields,
) -> Result<ViewerConversationResult, ViewerReadError> {
    let project = |node: &Value| decode_project(node, fields);
    let projects = ViewerScope::Project;
    match kind {
        ViewerSearch::Reviewers => graphql_data(bytes, |data| {
            let people = field(repository_node(data)?, "assignableUsers", object)?;
            connection(people, 30, |node| decode_reviewer(node, fields))
        })
        .map(ViewerConversationResult::Reviewers),
        ViewerSearch::Labels => graphql_data(bytes, |data| {
            connection(
                field(repository_node(data)?, "labels", object)?,
                50,
                metadata::label,
            )
        })
        .map(ViewerConversationResult::Labels),
        ViewerSearch::Milestones => graphql_data(bytes, |data| {
            let milestones = field(repository_node(data)?, "milestones", object)?;
            connection(milestones, 50, |node| metadata::milestone(node, fields))
        })
        .map(ViewerConversationResult::Milestones),
        ViewerSearch::RepositoryProjects => scoped_data(bytes, projects, |data| {
            connection(
                field(repository_node(data)?, "projectsV2", object)?,
                50,
                project,
            )
        })
        .map(ViewerConversationResult::Projects),
        ViewerSearch::OwnerProjects => {
            scoped_data(bytes, projects, |data| owned(data, "projectsV2", project))
                .map(ViewerConversationResult::Projects)
        }
        ViewerSearch::Teams => scoped_data(bytes, ViewerScope::ReadOrg, |data| {
            owned(data, "teams", |node| team(node, fields))
        })
        .map(ViewerConversationResult::Teams),
    }
}

/// A connection of the repository's owner. An owner type without it has an empty page.
fn owned<T>(
    data: &Value,
    name: &'static str,
    decode: impl Fn(&Value) -> Result<T, ViewerReadError>,
) -> Result<ViewerConnection<T>, ViewerReadError> {
    let owner = field(repository_node(data)?, "owner", object)?;
    match optional(owner, name, object)? {
        Some(value) => connection(value, 50, decode),
        None => Ok(ViewerConnection::empty()),
    }
}

fn team(value: &Value, fields: &impl DetailFields) -> Result<ViewerTeam, ViewerReadError> {
    Ok(ViewerTeam {
        id: field(value, "id", string)?,
        name: field(value, "name", string)?,
        slug: field(value, "slug", string)?,
        avatar_url: optional(value, "avatarUrl", |value| fields.url(value.as_str()?))?,
        url: optional(value, "url", |value| fields.url(value.as_str()?))?,
    })
}
