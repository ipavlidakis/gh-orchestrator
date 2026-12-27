use super::actions::{ActionStep, Reference};
use super::{Endpoints, RepositoryRequest, Signal, Step};
use crate::json::append_json_string;
use crate::reads::{LARGE_RESPONSE_BYTES, ReadKind, ReadRequest};
use std::fmt::Write;

const COMMENT_FIELDS: &str = "totalCount pageInfo { hasNextPage endCursor }\nnodes { url bodyText createdAt author { login } }";

const WORKFLOW_FIELDS: &str = "headRefOid
commits(last: 1) { nodes { commit {
  oid
  checkSuites(first: 15) {
    totalCount pageInfo { hasNextPage endCursor }
    nodes { id workflowRun { resourcePath workflow { name } } }
  }
} } }";

fn thread_fields(after: &str) -> String {
    format!(
        "reviewThreads(first: 10{after}) {{
  totalCount pageInfo {{ hasNextPage endCursor }}
  nodes {{
    id path isResolved isOutdated
    comments(first: 10) {{ {COMMENT_FIELDS} }}
  }}
}}"
    )
}

impl Endpoints {
    pub(super) fn request(&self, repository: &RepositoryRequest, step: &Step) -> ReadRequest {
        let (owner, name) = repository.address();
        let (operation, query, variables) = match step {
            Step::Listing { compact, cursor } => {
                let comments = !compact && repository.requests(Signal::UnresolvedComments);
                let actions = !compact && repository.requests_actions();
                let page_size = if comments || actions { 40 } else { 100 };
                let review = if repository.requests(Signal::Reviews) {
                    "reviewDecision"
                } else {
                    ""
                };
                let threads = if comments {
                    thread_fields("")
                } else {
                    String::new()
                };
                let workflows = if actions { WORKFLOW_FIELDS } else { "" };
                let query = format!("query NotificationPullRequests($owner: String!, $name: String!, $cursor: String) {{
  repository(owner: $owner, name: $name) {{
    isArchived
    pullRequests(states: OPEN, orderBy: {{field: CREATED_AT, direction: DESC}}, first: {page_size}, after: $cursor) {{
      totalCount pageInfo {{ hasNextPage endCursor }}
      nodes {{
        number title url author {{ login }}
        {review}
        {threads}
        {workflows}
      }}
    }}
  }}
}}");
                let mut variables = String::new();
                if let Some(cursor) = cursor {
                    string_variable(&mut variables, "cursor", cursor);
                    variables.push(',');
                }
                string_variable(&mut variables, "name", name);
                variables.push(',');
                string_variable(&mut variables, "owner", owner);
                ("notificationPullRequests", query, variables)
            }
            Step::Threads { number, cursor, .. } => {
                let fields = thread_fields(", after: $after");
                let (query, variables) = pull_request_page(owner, name, *number, cursor, &fields);
                ("notificationReviewThreads", query, variables)
            }
            Step::Replies { cursor, thread, .. } => {
                let query = format!(
                    "query NotificationReviewComments($id: ID!, $cursor: String!) {{
  node(id: $id) {{ ... on PullRequestReviewThread {{
    id path isResolved isOutdated
    comments(first: 10, after: $cursor) {{ {COMMENT_FIELDS} }}
  }} }}
}}"
                );
                let mut variables = String::new();
                string_variable(&mut variables, "cursor", cursor);
                variables.push(',');
                string_variable(&mut variables, "id", &thread.id);
                ("notificationReviewComments", query, variables)
            }
            Step::Actions(ActionStep::Suites { number, cursor, .. }) => {
                let fields = WORKFLOW_FIELDS.replace(
                    "checkSuites(first: 15)",
                    "checkSuites(first: 15, after: $after)",
                );
                let (query, variables) = pull_request_page(owner, name, *number, cursor, &fields);
                ("notificationCheckSuites", query, variables)
            }
            Step::Actions(ActionStep::Run { reference, .. }) => {
                return self.actions_request(reference, "notificationWorkflowRun", "");
            }
            Step::Actions(ActionStep::Jobs {
                reference,
                run,
                page,
                ..
            }) => {
                let mut suffix = format!("/attempts/{}/jobs", run.attempt);
                if *page > 1 {
                    write!(suffix, "?page={page}").unwrap();
                }
                return self
                    .actions_request(reference, "listWorkflowRunJobs", &suffix)
                    .with_maximum_response_bytes(LARGE_RESPONSE_BYTES);
            }
        };
        let mut body = String::from("{\"query\":");
        append_json_string(&mut body, &query);
        write!(body, ",\"variables\":{{{variables}}}}}").unwrap();
        ReadRequest::new(
            self.graphql_origin.clone(),
            &self.graphql_target,
            operation,
            ReadKind::GraphQl,
            Some(body.into_bytes()),
        )
        .with_header("Accept", "application/json")
        .with_header("Content-Type", "application/json")
    }

    fn actions_request(&self, reference: &Reference, operation: &str, suffix: &str) -> ReadRequest {
        let base = self.rest_base_path.trim_end_matches('/');
        let target = format!(
            "{base}/repos/{}/actions/runs/{}{suffix}",
            reference.repository, reference.id
        );
        ReadRequest::new(
            self.rest_origin.clone(),
            target,
            operation,
            ReadKind::Rest,
            None,
        )
        .with_header("Accept", "application/json")
    }
}

fn pull_request_page(
    owner: &str,
    name: &str,
    number: i64,
    cursor: &str,
    fields: &str,
) -> (String, String) {
    let query = format!(
        "query PRViewer($owner: String!, $name: String!, $number: Int!, $after: String) {{
  repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {fields} }} }}
}}"
    );
    let mut variables = String::new();
    string_variable(&mut variables, "after", cursor);
    variables.push(',');
    string_variable(&mut variables, "name", name);
    write!(variables, ",\"number\":{number},").unwrap();
    string_variable(&mut variables, "owner", owner);
    (query, variables)
}

fn string_variable(variables: &mut String, key: &str, value: &str) {
    write!(variables, "\"{key}\":").unwrap();
    append_json_string(variables, value);
}
