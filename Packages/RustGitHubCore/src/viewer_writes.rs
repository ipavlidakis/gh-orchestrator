//! Offline policy for marking and unmarking a pull request file as viewed.

use crate::dashboard::{DashboardAddress, DashboardGeneration};
use crate::dashboard_details::DashboardScope;
use crate::json::{self, Value, append_json_string, swift_integer};
use crate::reads::{
    Clock, Completion, Origin, RateLimit, ReadCoordinator, ReadError, ReadKind, ReadRequest,
    ReadScope, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{DiffRevision, ViewerEndpoints, ViewerError, ViewerReads};
use std::collections::HashSet;

const PREFLIGHT: &str = "pullRequestDiffWritePreflight";
const MUTATION: &str = "setPullRequestFileViewed";
const REVISION_FIELDS: &str = "id baseRefOid headRefOid";
const RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const WRITE_LIMIT: usize = 16_384;

/// A mark or unmark command carrying the immutable private wire ID and the
/// revision from which the user selected the file.
pub struct FileViewedCommand {
    pub id: u128,
    pub path: String,
    pub viewed: bool,
    pub expected: DiffRevision,
}

/// Access to the original viewer on the serial runtime. The host gives each
/// viewer on each physical peer a distinct ID and issues a new ID on rebind.
pub struct FileViewedScope<'a> {
    pub viewer_id: u128,
    pub viewer: &'a mut ViewerReads,
    pub dashboard: DashboardScope<'a>,
}

/// File-viewed command receipts for the service's current account and
/// configuration generation. Keep one ledger across peer/lease replacement
/// within the same generation. An admitted ID is never reused in this ledger.
pub struct FileViewedWrites {
    generation: DashboardGeneration,
    commands: HashSet<u128>,
}

/// A pre-dispatch failure. No mutation POST has been submitted.
#[derive(Debug, Eq, PartialEq)]
pub enum FileViewedPreflightError {
    DuplicateCommand,
    CapacityExceeded,
    StaleViewer(ViewerError),
    TargetChanged,
    UnexpectedCompletion,
    Read(ReadError),
    GraphQlRejected,
    InvalidResponse,
}

/// The preflight subscriber and any matching reads it replaced. Route those
/// completions to their original callers even when the new admission fails.
pub struct FileViewedAdmission {
    pub preflight: Result<FileViewedPreflight, FileViewedPreflightError>,
    pub invalidated: Vec<Completion>,
}

/// A preflight bound to one command, subscriber, viewer and credential lease.
pub struct FileViewedPreflight {
    target: Target,
    subscription: Subscription,
    post: FileViewedPost,
}

/// Credential-free inputs to a single direct POST. Resolve authentication by
/// `scope` at dispatch and use JSON Accept and Content-Type headers. The host
/// submits this request at most once through its authenticated write transport.
pub struct FileViewedPost {
    pub command_id: u128,
    pub scope: ReadScope,
    pub origin: Origin,
    pub target: String,
    pub operation: &'static str,
    pub body: Vec<u8>,
}

/// The original command after handing its POST to the transport. Keep this
/// value with that attempt and consume it once, including on transport loss.
pub struct FileViewedSubmission(Target);

/// A definite upstream denial with no raw GitHub error text.
#[derive(Debug, Eq, PartialEq)]
pub enum FileViewedRejection {
    HttpStatus(u16),
    RateLimited(RateLimit),
    GraphQlRejected,
}

/// The result on the original viewer. An acknowledgement confirms GitHub
/// returned the expected revision. The app separately asks for its original
/// catalog page through the existing fresh file-viewed read to observe the flag.
#[derive(Debug, Eq, PartialEq)]
pub enum FileViewedOutcome {
    Acknowledged,
    Rejected(FileViewedRejection),
    Uncertain { command_id: u128 },
}

struct Target {
    command: FileViewedCommand,
    viewer_id: u128,
    generation: DashboardGeneration,
    address: DashboardAddress,
    scope: ReadScope,
}

impl Target {
    fn check(
        &self,
        context: FileViewedScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), FileViewedPreflightError> {
        if self.viewer_id != context.viewer_id
            || self.generation != context.dashboard.generation
            || self.scope != context.viewer.scope()
            || &self.address != context.viewer.address()
        {
            return Err(FileViewedPreflightError::StaleViewer(ViewerError::Retired));
        }
        context
            .viewer
            .synchronize_conversation(context.dashboard, reads)
            .map_err(FileViewedPreflightError::StaleViewer)?;
        check_file(context.viewer, &self.command)
    }
}

impl FileViewedWrites {
    pub fn new(generation: DashboardGeneration) -> Self {
        Self {
            generation,
            commands: HashSet::new(),
        }
    }

    /// Admits the ID once and requests a fresh GitHub revision for the selected
    /// file. The current catalog proves path membership. The account-private
    /// flag uses the issuing GitHub credential and upstream access checks.
    pub fn begin(
        &mut self,
        command: FileViewedCommand,
        context: FileViewedScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> FileViewedAdmission {
        let mut invalidated = Vec::new();
        let result = (|| {
            if self.generation != context.dashboard.generation {
                return Err(FileViewedPreflightError::StaleViewer(ViewerError::Retired));
            }
            if self.commands.contains(&command.id) {
                return Err(FileViewedPreflightError::DuplicateCommand);
            }
            if self.commands.len() == WRITE_LIMIT {
                return Err(FileViewedPreflightError::CapacityExceeded);
            }
            let target = Target {
                command,
                viewer_id: context.viewer_id,
                generation: context.dashboard.generation,
                address: context.viewer.address().clone(),
                scope: context.viewer.scope(),
            };
            target.check(context, reads)?;
            self.commands.insert(target.command.id);
            let request = preflight_request(endpoints, &target.address);
            invalidated = reads.invalidate_authenticated(target.scope, |candidate| {
                candidate.operation == PREFLIGHT
                    && candidate.kind == ReadKind::GraphQl
                    && candidate.origin == request.origin
                    && candidate.target == request.target
                    && matches_address(candidate.body.as_deref(), &target.address)
            });
            let subscription = reads
                .subscribe(target.scope, request)
                .map_err(FileViewedPreflightError::Read)?;
            let post = mutation_request(endpoints, &target);
            Ok(FileViewedPreflight {
                target,
                subscription,
                post,
            })
        })();
        FileViewedAdmission {
            preflight: result,
            invalidated,
        }
    }
}

impl FileViewedPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Checks the exact subscriber and revalidates the original viewer before
    /// handing one POST to the serial runtime. Dropping this preflight discards
    /// its authority to send. The command ID remains reserved.
    pub fn submit(
        self,
        completion: Completion,
        context: FileViewedScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        send: impl FnOnce(FileViewedPost),
    ) -> Result<FileViewedSubmission, FileViewedPreflightError> {
        self.target.check(context, reads)?;
        if completion.scope != self.target.scope || completion.subscription != self.subscription {
            return Err(FileViewedPreflightError::UnexpectedCompletion);
        }
        let bytes = completion.result.map_err(FileViewedPreflightError::Read)?;
        let envelope = json::parse(&bytes, RESPONSE_LIMIT)
            .map_err(|_| FileViewedPreflightError::InvalidResponse)?;
        match graph_ql_errors(&envelope) {
            Some(Errors::None) => {}
            Some(_) => return Err(FileViewedPreflightError::GraphQlRejected),
            None => return Err(FileViewedPreflightError::InvalidResponse),
        }
        let data = envelope
            .get("data")
            .and_then(Value::as_object)
            .ok_or(FileViewedPreflightError::InvalidResponse)?;
        let revision = data
            .get("repository")
            .and_then(|repository| repository.get("pullRequest"));
        if !revision_matches(revision, &self.target.command.expected)
            .ok_or(FileViewedPreflightError::InvalidResponse)?
        {
            return Err(FileViewedPreflightError::TargetChanged);
        }
        send(self.post);
        Ok(FileViewedSubmission(self.target))
    }
}

impl FileViewedSubmission {
    /// Classifies the original reply only while its viewer and lease are live.
    /// A lost reply or retired viewer leaves the original command uncertain.
    /// The caller can reconcile through the separate fresh file-viewed read;
    /// this method never resubmits the command.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        context: FileViewedScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> FileViewedOutcome {
        let uncertain = FileViewedOutcome::Uncertain {
            command_id: self.0.command.id,
        };
        if self.0.check(context, reads).is_err() {
            return uncertain;
        }
        let Ok(response) = response else {
            return uncertain;
        };
        if let Some(limit) = response.rate_limit {
            return FileViewedOutcome::Rejected(FileViewedRejection::RateLimited(limit));
        }
        match response.status {
            408 | 500..=599 => return uncertain,
            200..=299 => {}
            status => return FileViewedOutcome::Rejected(FileViewedRejection::HttpStatus(status)),
        }
        let Ok(envelope) = json::parse(&response.body, RESPONSE_LIMIT) else {
            return uncertain;
        };
        match graph_ql_errors(&envelope) {
            Some(Errors::Rejected) => {
                return FileViewedOutcome::Rejected(FileViewedRejection::GraphQlRejected);
            }
            Some(Errors::None) => {}
            _ => return uncertain,
        }
        let revision = envelope
            .get("data")
            .and_then(|data| data.get("action"))
            .and_then(|action| action.get("pullRequest"));
        if revision_matches(revision, &self.0.command.expected) == Some(true) {
            FileViewedOutcome::Acknowledged
        } else {
            uncertain
        }
    }
}

fn check_file(
    viewer: &ViewerReads,
    command: &FileViewedCommand,
) -> Result<(), FileViewedPreflightError> {
    let expected = &command.expected;
    if expected.id.is_empty()
        || expected.base.is_empty()
        || expected.head.is_empty()
        || command.path.is_empty()
        || viewer.diff_revision() != Some(expected)
        || !viewer.catalog().is_some_and(|catalog| {
            &catalog.revision == expected && catalog.file(&command.path).is_some()
        })
    {
        return Err(FileViewedPreflightError::TargetChanged);
    }
    Ok(())
}

fn preflight_request(endpoints: &ViewerEndpoints, address: &DashboardAddress) -> ReadRequest {
    let query = format!(
        "query PRViewer($owner: String!, $name: String!, $number: Int!) {{\n  \
         repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ {REVISION_FIELDS} }} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"name\":");
    append_json_string(&mut body, &address.repository);
    body.push_str(",\"number\":");
    body.push_str(&address.number.to_string());
    body.push_str(",\"owner\":");
    append_json_string(&mut body, &address.owner);
    body.push_str("}}");
    ReadRequest::new(
        endpoints.graphql_origin.clone(),
        &endpoints.graphql_target,
        PREFLIGHT,
        ReadKind::GraphQl,
        Some(body.into_bytes()),
    )
    .with_header("accept", "application/json")
    .with_header("content-type", "application/json")
}

fn mutation_request(endpoints: &ViewerEndpoints, target: &Target) -> FileViewedPost {
    let (definition, mutation) = if target.command.viewed {
        ("MarkFileAsViewedInput", "markFileAsViewed")
    } else {
        ("UnmarkFileAsViewedInput", "unmarkFileAsViewed")
    };
    let query = format!(
        "mutation PRFileViewed($input: {definition}!) {{\n  \
         action: {mutation}(input: $input) {{ pullRequest {{ {REVISION_FIELDS} }} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"input\":{\"path\":");
    append_json_string(&mut body, &target.command.path);
    body.push_str(",\"pullRequestId\":");
    append_json_string(&mut body, &target.command.expected.id);
    body.push_str("}}}");
    FileViewedPost {
        command_id: target.command.id,
        scope: target.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation: MUTATION,
        body: body.into_bytes(),
    }
}

fn graphql_body(query: &str) -> String {
    let mut body = String::from("{\"query\":");
    append_json_string(&mut body, query);
    body.push_str(",\"variables\":{");
    body
}

fn matches_address(bytes: Option<&[u8]>, address: &DashboardAddress) -> bool {
    let Some(body) = bytes.and_then(|bytes| json::parse(bytes, RESPONSE_LIMIT).ok()) else {
        return false;
    };
    let Some(variables) = body.get("variables") else {
        return false;
    };
    variables.get("number").and_then(swift_integer) == Some(address.number)
        && variables
            .get("owner")
            .and_then(Value::as_str)
            .is_some_and(|owner| owner.eq_ignore_ascii_case(&address.owner))
        && variables
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(&address.repository))
}

fn revision_matches(revision: Option<&Value>, expected: &DiffRevision) -> Option<bool> {
    let revision = revision?;
    let id = revision.get("id")?.as_str()?;
    let base = revision.get("baseRefOid")?.as_str()?;
    let head = revision.get("headRefOid")?.as_str()?;
    Some(id == expected.id && base == expected.base && head == expected.head)
}

enum Errors {
    None,
    Rejected,
    Ambiguous,
}

fn graph_ql_errors(envelope: &Value) -> Option<Errors> {
    envelope.as_object()?;
    let errors = match envelope.get("errors") {
        None | Some(Value::Null) => return Some(Errors::None),
        Some(errors) => errors.as_array()?,
    };
    let mut result = Errors::None;
    for error in errors {
        if error.get("message")?.as_str()?.trim().is_empty() {
            continue;
        }
        let top_level = match error.get("path") {
            None | Some(Value::Null) => true,
            Some(path) => path.as_array().is_some_and(|path| path.len() <= 1),
        };
        let definite = matches!(
            error.get("type").and_then(Value::as_str),
            Some(
                "FORBIDDEN"
                    | "UNAUTHORIZED"
                    | "INSUFFICIENT_SCOPES"
                    | "NOT_FOUND"
                    | "UNPROCESSABLE"
            )
        );
        if !top_level || !definite {
            return Some(Errors::Ambiguous);
        }
        result = Errors::Rejected;
    }
    Some(result)
}
