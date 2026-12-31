use super::{
    ChangedFile, DiffRevision, FILE_PAGE_SIZE, FileCatalogPage, FilePatch, ViewerError, ViewerRead,
    PatchSource, ViewerReads, ViewerRequest, commits,
};
use crate::dashboard::{DashboardAddress, DashboardGeneration};
use crate::json::{self, Value, append_json_string, swift_integer};
use crate::reads::{
    Clock, Completion, LARGE_RESPONSE_BYTES, Origin, PATCH_RESPONSE_BYTES, ReadCoordinator,
    ReadError, ReadKind, ReadRequest, Subscription, Transport,
};

pub(super) const FILE_CATALOG_OPERATION: &str = "pullRequestDiffCatalog";

/// Configured endpoints split into the representation used by the read coordinator.
pub struct ViewerEndpoints {
    pub rest_origin: Origin,
    /// The encoded base path, starting with a slash when nonempty.
    pub rest_base_path: String,
    pub graphql_origin: Origin,
    /// The complete encoded GraphQL path and query for the configured endpoint.
    pub graphql_target: String,
}

pub type ViewerFilesEndpoints = ViewerEndpoints;

/// A subscriber paired with its original viewer request for reply correlation.
#[derive(Debug)]
pub struct ViewerFilesSubscription {
    subscription: Subscription,
    request: ViewerRequest,
}

impl ViewerFilesSubscription {
    /// Identifies this subscriber for completion routing or coordinator cancellation.
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }
}

/// A viewer read that could not publish a result.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerReadError {
    Viewer(ViewerError),
    Read(ReadError),
    Json(json::Error),
    InvalidField(&'static str),
    GraphQl(Vec<String>),
    MissingData,
    MissingPullRequest,
    /// The token has no such scope. GitHub then refuses the whole query.
    MissingScope(ViewerScope),
}

/// A token scope that the summary and the conversation do not need.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerScope {
    Project,
    ReadOrg,
}

pub type ViewerFilesError = ViewerReadError;

impl From<ViewerError> for ViewerReadError {
    fn from(error: ViewerError) -> Self {
        Self::Viewer(error)
    }
}

impl ViewerReads {
    /// Admits a pending catalog, patch, or revision read through the shared
    /// coordinator. The runtime keeps the subscriber for completion routing.
    pub fn subscribe_files_read(
        &mut self,
        request: &ViewerRequest,
        generation: DashboardGeneration,
        endpoints: &ViewerFilesEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<ViewerFilesSubscription, ViewerFilesError> {
        self.synchronize(generation, reads)?;
        self.check_pending_files_read(request)?;
        let read = endpoints.request(self.address(), request.read())?;
        match reads.subscribe(self.scope(), read) {
            Ok(subscription) => Ok(ViewerFilesSubscription {
                subscription,
                request: request.clone(),
            }),
            Err(error) => {
                self.abandon(request);
                Err(ViewerFilesError::Read(error))
            }
        }
    }

    /// Consumes the matching result from the shared coordinator. A successful
    /// REST reply returns the revision request needed before patch publication.
    /// The request and lease are checked before decoding any body.
    pub fn complete_files_read(
        &mut self,
        subscribed: &ViewerFilesSubscription,
        completion: Completion,
        generation: DashboardGeneration,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Option<ViewerRequest>, ViewerFilesError> {
        self.synchronize(generation, reads)?;
        if completion.scope != self.scope() || completion.subscription != subscribed.subscription {
            return Err(ViewerError::UnexpectedReply.into());
        }
        let request = &subscribed.request;
        self.check_pending_files_read(request)?;

        let result = completion
            .result
            .map_err(ViewerFilesError::Read)
            .and_then(|bytes| self.apply_files_body(request, &bytes));
        if result.is_err() {
            self.abandon(request);
        }
        result
    }

    fn check_pending_files_read(&self, request: &ViewerRequest) -> Result<(), ViewerError> {
        if request.matches(self.files_pending.as_ref())
            || self.awaits_patches(request)
            || self.texts_pending.iter().any(|pending| request.matches(Some(pending)))
        {
            Ok(())
        } else {
            Err(ViewerError::UnexpectedReply)
        }
    }

    fn apply_files_body(
        &mut self,
        request: &ViewerRequest,
        bytes: &[u8],
    ) -> Result<Option<ViewerRequest>, ViewerFilesError> {
        match request.read() {
            ViewerRead::Files { .. } => self.accept_files(request, catalog_page(bytes)?)?,
            ViewerRead::PatchPage { source, .. } => {
                let verify = match source {
                    PatchSource::PullRequest => {
                        self.accept_patches(request, patch_rows(bytes)?)?
                    }
                    source => {
                        let payload = commits::payload(source, bytes)?.into();
                        self.slot(request)
                            .accept(request, Vec::new(), Some(payload))?
                    }
                };
                return Ok(Some(verify));
            }
            ViewerRead::DiffRevision => {
                self.confirm_patches(request, &pull_request(bytes, revision)?)?
            }
            ViewerRead::FileText { .. } => {
                let head = graphql_data(bytes, |data| {
                    field(pull_request_node(data)?, "headRefOid", string)
                })?;
                self.accept_file_text(request, &head)?
            }
            ViewerRead::Conversation => return Err(ViewerError::UnexpectedReply.into()),
        }
        Ok(None)
    }
}

impl ViewerEndpoints {
    /// REST write path for a standalone review comment on a bound pull request.
    pub fn file_comment_target(&self, address: &DashboardAddress) -> String {
        format!(
            "{}/repos/{}/{}/pulls/{}/comments",
            self.rest_base_path.trim_end_matches('/'),
            address.owner,
            address.repository,
            address.number,
        )
    }

    fn request(
        &self,
        address: &DashboardAddress,
        read: &ViewerRead,
    ) -> Result<ReadRequest, ViewerError> {
        let request = match read {
            ViewerRead::Files { after } => self.catalog_request(address, after.as_deref()),
            ViewerRead::DiffRevision => self.graphql(
                address,
                None,
                "pullRequestDiffRevision",
                "id baseRefOid headRefOid",
            ),
            ViewerRead::PatchPage { number, source } => {
                let repository = format!(
                    "{}/repos/{}/{}",
                    self.rest_base_path.trim_end_matches('/'),
                    address.owner,
                    address.repository,
                );
                let pull = format!("{repository}/pulls/{}", address.number);
                let (target, operation) = match source {
                    PatchSource::PullRequest => (
                        format!("{pull}/files?per_page={FILE_PAGE_SIZE}&page={number}"),
                        "pullRequestDiffPatches",
                    ),
                    PatchSource::Commits => (
                        format!(
                            "{pull}/commits?per_page={}&page={number}",
                            super::COMMIT_PAGE_SIZE
                        ),
                        "pullRequestCommits",
                    ),
                    // GitHub sets the page size of a commit's files.
                    PatchSource::Commit(id) => (
                        format!("{repository}/commits/{id}?page={number}"),
                        "pullRequestCommit",
                    ),
                };
                ReadRequest::new(
                    self.rest_origin.clone(),
                    target,
                    operation,
                    ReadKind::Rest,
                    None,
                )
                .with_header("accept", "application/json")
                .with_maximum_response_bytes(PATCH_RESPONSE_BYTES)
            }
            ViewerRead::FileText { path, head } => self.file_text_request(address, path, head),
            ViewerRead::Conversation => return Err(ViewerError::UnexpectedReply),
        };
        Ok(request)
    }

    /// GraphQL `Repository.object` with a `commit:path` expression gives the `Blob` of the
    /// file. The base repository also has the head commits of forks.
    fn file_text_request(
        &self,
        address: &DashboardAddress,
        path: &str,
        head: &str,
    ) -> ReadRequest {
        let query = "query PRViewer($owner: String!, $name: String!, $number: Int!, \
             $expression: String!) {\n  repository(owner: $owner, name: $name) { \
             pullRequest(number: $number) { headRefOid } \
             object(expression: $expression) { ... on Blob { byteSize isBinary isTruncated text } } }\n}";
        self.graphql_with_cursor("pullRequestDiffFileText", query, None, |body| {
            body.push_str("\"expression\":");
            append_json_string(body, &format!("{head}:{path}"));
            body.push_str(",\"name\":");
            append_json_string(body, &address.repository);
            body.push_str(",\"number\":");
            body.push_str(&address.number.to_string());
            body.push_str(",\"owner\":");
            append_json_string(body, &address.owner);
        })
        .with_maximum_response_bytes(LARGE_RESPONSE_BYTES)
    }

    pub(super) fn catalog_request(
        &self,
        address: &DashboardAddress,
        after: Option<&str>,
    ) -> ReadRequest {
        self.graphql(
            address,
            after,
            FILE_CATALOG_OPERATION,
            &format!(
                "id baseRefOid headRefOid changedFiles
\
                 files(first: {FILE_PAGE_SIZE}, after: $after) {{
  \
                 pageInfo {{ hasNextPage endCursor }}
  \
                 nodes {{ path additions deletions changeType viewerViewedState }}
}}"
            ),
        )
        .with_maximum_response_bytes(LARGE_RESPONSE_BYTES)
    }

    pub(crate) fn graphql(
        &self,
        address: &DashboardAddress,
        after: Option<&str>,
        operation: &'static str,
        fields: &str,
    ) -> ReadRequest {
        let cursor = if fields.contains("$after") {
            ", $after: String"
        } else {
            ""
        };
        let query = format!(
            "query PRViewer($owner: String!, $name: String!, $number: Int!{cursor}) {{\n  \
             repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {fields} }} }}\n}}"
        );
        self.graphql_with_cursor(operation, &query, after, |body| {
            body.push_str("\"name\":");
            append_json_string(body, &address.repository);
            body.push_str(",\"number\":");
            body.push_str(&address.number.to_string());
            body.push_str(",\"owner\":");
            append_json_string(body, &address.owner);
        })
    }

    pub(crate) fn graphql_with_cursor(
        &self,
        operation: &'static str,
        query: &str,
        after: Option<&str>,
        append_variables: impl FnOnce(&mut String),
    ) -> ReadRequest {
        let mut body = String::from("{\"query\":");
        append_json_string(&mut body, query);
        body.push_str(",\"variables\":{");
        if let Some(after) = after {
            body.push_str("\"after\":");
            append_json_string(&mut body, after);
            body.push(',');
        }
        append_variables(&mut body);
        body.push_str("}}");

        ReadRequest::new(
            self.graphql_origin.clone(),
            self.graphql_target.clone(),
            operation,
            ReadKind::GraphQl,
            Some(body.into_bytes()),
        )
        .with_header("content-type", "application/json")
        .with_header("accept", "application/json")
    }
}

pub(super) fn catalog_page(bytes: &[u8]) -> Result<FileCatalogPage, ViewerFilesError> {
    pull_request(bytes, decode_catalog)
}

fn decode_catalog(pr: &Value) -> Result<FileCatalogPage, ViewerFilesError> {
    let connection = field(pr, "files", object)?;
    let info = field(connection, "pageInfo", object)?;
    let nodes = field(connection, "nodes", Value::as_array)?;
    if nodes.len() > FILE_PAGE_SIZE {
        return Err(ViewerError::InvalidFilePage.into());
    }
    Ok(FileCatalogPage {
        revision: revision(pr)?,
        changed_files: field(pr, "changedFiles", |value| {
            usize::try_from(swift_integer(value)?).ok()
        })?,
        files: nodes
            .iter()
            .filter(|node| !node.is_null())
            .map(changed_file)
            .collect::<Result<_, _>>()?,
        has_next_page: field(info, "hasNextPage", Value::as_bool)?,
        end_cursor: optional(info, "endCursor", string)?,
    })
}

fn changed_file(value: &Value) -> Result<ChangedFile, ViewerFilesError> {
    Ok(ChangedFile {
        path: field(value, "path", string)?,
        additions: field(value, "additions", swift_integer)?,
        deletions: field(value, "deletions", swift_integer)?,
        change_type: field(value, "changeType", string)?,
        viewer_viewed_state: field(value, "viewerViewedState", string)?,
    })
}

fn patch_rows(bytes: &[u8]) -> Result<Vec<FilePatch>, ViewerFilesError> {
    let value = json::parse(bytes, PATCH_RESPONSE_BYTES).map_err(ViewerFilesError::Json)?;
    let rows = value
        .as_array()
        .ok_or(ViewerFilesError::InvalidField("patches"))?;
    if rows.len() > FILE_PAGE_SIZE {
        return Err(ViewerError::InvalidPatchPage.into());
    }
    rows.iter()
        .map(|row| {
            Ok(FilePatch {
                filename: field(row, "filename", string)?,
                previous_filename: optional(row, "previous_filename", string)?,
                sha: field(row, "sha", string)?,
                patch: optional(row, "patch", string)?,
            })
        })
        .collect()
}

fn revision(value: &Value) -> Result<DiffRevision, ViewerFilesError> {
    Ok(DiffRevision {
        id: field(value, "id", string)?,
        base: field(value, "baseRefOid", string)?,
        head: field(value, "headRefOid", string)?,
    })
}

pub(crate) fn pull_request<T>(
    bytes: &[u8],
    decode: impl FnOnce(&Value) -> Result<T, ViewerReadError>,
) -> Result<T, ViewerReadError> {
    graphql_data(bytes, |data| decode(pull_request_node(data)?))
}

pub(crate) fn repository_node(data: &Value) -> Result<&Value, ViewerReadError> {
    optional(data, "repository", object)?.ok_or(ViewerReadError::MissingPullRequest)
}

pub(crate) fn pull_request_node(data: &Value) -> Result<&Value, ViewerReadError> {
    optional(repository_node(data)?, "pullRequest", object)?
        .ok_or(ViewerReadError::MissingPullRequest)
}

pub(crate) fn graphql_data<T>(
    bytes: &[u8],
    decode: impl FnOnce(&Value) -> Result<T, ViewerReadError>,
) -> Result<T, ViewerReadError> {
    let envelope = json::parse(bytes, LARGE_RESPONSE_BYTES).map_err(ViewerFilesError::Json)?;
    if object(&envelope).is_none() {
        return Err(ViewerFilesError::InvalidField("response"));
    }
    if let Some(errors) = optional(&envelope, "errors", Value::as_array)? {
        let mut messages = Vec::new();
        for error in errors.iter().filter(|error| !hides_linked_issue(error)) {
            let message = field(error, "message", Value::as_str)?.trim();
            if !message.is_empty() {
                messages.push(message.into());
            }
        }
        if !messages.is_empty() {
            return Err(ViewerFilesError::GraphQl(messages));
        }
    }
    let data = optional(&envelope, "data", object)?.ok_or(ViewerFilesError::MissingData)?;
    decode(data)
}

/// GitHub reports a linked issue in a repository the viewer cannot read as an
/// error beside otherwise complete data. That must not hide the pull request.
fn hides_linked_issue(error: &Value) -> bool {
    let path = error.get("path").and_then(Value::as_array);
    path.and_then(|path| path.get(2)).and_then(Value::as_str) == Some("closingIssuesReferences")
}

/// Decodes a reply to a query that needs `scope`, and reports a token without it.
pub(crate) fn scoped_data<T>(
    bytes: &[u8],
    scope: ViewerScope,
    decode: impl FnOnce(&Value) -> Result<T, ViewerReadError>,
) -> Result<T, ViewerReadError> {
    graphql_data(bytes, decode).map_err(|error| match error {
        ViewerReadError::GraphQl(_) if lacks_scope(bytes) => ViewerReadError::MissingScope(scope),
        error => error,
    })
}

fn lacks_scope(bytes: &[u8]) -> bool {
    json::parse(bytes, LARGE_RESPONSE_BYTES).is_ok_and(|envelope| {
        let errors = envelope.get("errors").and_then(Value::as_array);
        errors.is_some_and(|errors| {
            errors.iter().any(|error| {
                error.get("type").and_then(Value::as_str) == Some("INSUFFICIENT_SCOPES")
            })
        })
    })
}

pub(crate) fn matches_graphql_variables(
    request: &ReadRequest,
    operation: &str,
    matches: impl FnOnce(&Value) -> bool,
) -> bool {
    if request.kind != ReadKind::GraphQl || request.operation != operation {
        return false;
    }
    request
        .body
        .as_deref()
        .and_then(|bytes| json::parse(bytes, LARGE_RESPONSE_BYTES).ok())
        .is_some_and(|body| body.get("variables").is_some_and(matches))
}

pub(crate) fn matches_pull_request(variables: &Value, address: &DashboardAddress) -> bool {
    variables
        .get("owner")
        .and_then(Value::as_str)
        .is_some_and(|owner| owner.eq_ignore_ascii_case(&address.owner))
        && variables
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(&address.repository))
        && variables.get("number").and_then(swift_integer) == Some(address.number)
}

pub(crate) fn field<'a, T>(
    object: &'a Value,
    name: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<T, ViewerFilesError> {
    object
        .get(name)
        .and_then(decode)
        .ok_or(ViewerFilesError::InvalidField(name))
}

pub(crate) fn optional<'a, T>(
    object: &'a Value,
    name: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, ViewerFilesError> {
    match object.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => decode(value)
            .map(Some)
            .ok_or(ViewerFilesError::InvalidField(name)),
    }
}

pub(crate) fn object(value: &Value) -> Option<&Value> {
    value.as_object().map(|_| value)
}

pub(crate) fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}
