use super::{ViewerConnection, ViewerReviewer, connection, summary::decode_reviewer};
use crate::dashboard::DashboardAddress;
use crate::dashboard_details::DetailFields;
use crate::json::append_json_string;
use crate::reads::ReadRequest;
use crate::viewer::http::{field, graphql_data, object, optional};
use crate::viewer::{ViewerEndpoints, ViewerReadError};

const QUERY: &str =
    "query PRReviewers($owner: String!, $name: String!, $query: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    assignableUsers(first: 30, query: $query, after: $after) {
      nodes { id login name avatarUrl(size: 56) url } pageInfo { hasNextPage endCursor }
    }
  }
}";

pub(super) struct Search {
    pub query: String,
    pub next: Option<String>,
}

pub(super) fn request(
    endpoints: &ViewerEndpoints,
    address: &DashboardAddress,
    query: &str,
    after: Option<&str>,
) -> ReadRequest {
    endpoints.graphql_with_cursor("findPullRequestReviewers", QUERY, after, |body| {
        body.push_str("\"name\":");
        append_json_string(body, &address.repository);
        body.push_str(",\"owner\":");
        append_json_string(body, &address.owner);
        body.push_str(",\"query\":");
        append_json_string(body, query);
    })
}

pub(super) fn decode(
    bytes: &[u8],
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerReviewer>, ViewerReadError> {
    graphql_data(bytes, |data| {
        let repository =
            optional(data, "repository", object)?.ok_or(ViewerReadError::MissingPullRequest)?;
        connection(field(repository, "assignableUsers", object)?, 30, |node| {
            decode_reviewer(node, fields)
        })
    })
}
