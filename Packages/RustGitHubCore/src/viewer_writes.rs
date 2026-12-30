//! Offline policy for scoped pull request viewer writes.

mod comment;
mod comment_create;
mod conversation;
mod lifecycle;
mod line_comment;
mod merge;
mod metadata;
mod review;
mod reviewers;
mod summary;
mod text;

pub use comment::{
    CommentEditAdmission, CommentEditCommand, CommentEditDispatch, CommentEditFailure,
    CommentEditMutation, CommentEditNext, CommentEditOutcome, CommentEditPreflight,
    CommentEditReadback, CommentEditSubmission,
};
pub use comment_create::{
    CommentConfirmation, CommentConfirmationAdmission, CommentConfirmationRead,
    CommentCreateCommand, CommentCreateFailure, CommentCreateOutcome, CommentCreateSubmission,
    CommentCreateTarget,
};
pub use conversation::{
    ConversationAction, ConversationCommand, ConversationFailure, ConversationOutcome,
    ConversationSubmission, ConversationUpdate, DeleteCommentAdmission, DeleteCommentCommand,
    DeleteCommentPreflight, ReactionUpdate, ThreadResolutionUpdate,
};
pub use lifecycle::{
    LifecycleAction, LifecycleAdmission, LifecycleCommand, LifecycleDispatch, LifecycleFailure,
    LifecycleMutation, LifecycleNext, LifecycleOutcome, LifecyclePreflight, LifecycleReadback,
    LifecycleSubmission,
};
pub use line_comment::{
    DiffCommentCommand, DiffCommentLocation, DiffLineSelection, DiffSide, LineCommentAdmission,
    LineCommentCommand, LineCommentFailure, LineCommentPreflight, LineCommentSubmission,
    LineConfirmationAdmission, LineConfirmationRead,
};
pub use merge::{
    MergeAction, MergeAdmission, MergeCommand, MergeDispatch, MergeFailure, MergeMutation,
    MergeNext, MergeOutcome, MergePreflight, MergeReadback, MergeSubmission, MergeUpdate,
};
pub use metadata::{
    MetadataAdmission, MetadataChange, MetadataCommand, MetadataDispatch, MetadataFailure,
    MetadataMutation, MetadataNext, MetadataOutcome, MetadataPreflight, MetadataReadback,
    MetadataSubmission, MetadataUpdate,
};
pub use review::{
    ReviewAdmission, ReviewAnnotation, ReviewAnnotationsRead, ReviewCommand, ReviewConfirmation,
    ReviewConfirmationNext, ReviewEvent, ReviewFailure, ReviewOutcome, ReviewPreflight,
    ReviewRecentRead, ReviewRequest, ReviewSubmission,
};
pub use reviewers::{
    ReviewersAdmission, ReviewersCommand, ReviewersDispatch, ReviewersFailure, ReviewersOutcome,
    ReviewersPreflight, ReviewersSubmission, ReviewersUpdate,
};
pub use text::{
    TextAdmission, TextChange, TextCommand, TextDispatch, TextFailure, TextOutcome, TextPreflight,
    TextSubmission, TextUpdate,
};

use crate::dashboard::{DashboardAddress, DashboardGeneration};
use crate::dashboard_details::DashboardScope;
use crate::json::{self, Value, append_json_string, swift_integer};
use crate::reads::{
    Clock, Completion, Origin, RateLimit, ReadCoordinator, ReadError, ReadKind, ReadRequest,
    ReadScope, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{DiffRevision, ViewerEndpoints, ViewerError, ViewerReads, ViewerScope};
use std::collections::{HashSet, VecDeque};

const PREFLIGHT: &str = "pullRequestDiffWritePreflight";
const MUTATION: &str = "setPullRequestFileViewed";
const REVISION_FIELDS: &str = "id baseRefOid headRefOid";
const RESPONSE_LIMIT: usize = 4 * 1024 * 1024;
const WRITE_LIMIT: usize = 16_384;

fn is_blank(value: &str) -> bool {
    value.chars().all(is_swift_whitespace)
}

fn is_swift_whitespace(character: char) -> bool {
    // Foundation's whitespaceAndNewlineCharacterSet also includes U+200B.
    character.is_whitespace() || character == '\u{200b}'
}

fn mutation_uuid(value: u128) -> String {
    let hex = format!("{value:032X}");
    [
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-")
}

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
pub struct ViewerWriteScope<'a> {
    pub viewer_id: u128,
    pub viewer: &'a mut ViewerReads,
    pub dashboard: DashboardScope<'a>,
}

pub type FileViewedScope<'a> = ViewerWriteScope<'a>;

/// Command receipts for the service's current account and
/// configuration generation. Keep one ledger across peer/lease replacement
/// within the same generation. An admitted ID is never reused in this ledger.
pub struct ViewerWrites {
    generation: DashboardGeneration,
    commands: HashSet<u128>,
    review_receipts: VecDeque<review::Receipt>,
}

pub type FileViewedWrites = ViewerWrites;

/// A command rejected before acquiring authority to send a mutation.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerWriteAdmissionError {
    DuplicateCommand,
    CapacityExceeded,
    StaleViewer(ViewerError),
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
    GraphQlRejected(FileViewedGraphQlFailure),
    InvalidResponse,
}

/// Allowlisted classification of a GraphQL error, without GitHub's message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileViewedGraphQlFailure {
    pub reason: FileViewedGraphQlReason,
    /// GitHub's error code, or `None` when several errors disagree.
    pub code: Option<FileViewedGraphQlCode>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileViewedGraphQlReason {
    /// The organization has not approved the OAuth app that issued the token.
    OAuthAppRestricted,
    SamlRequired,
    IpNotAllowed,
    /// Any other denial, including one GitHub does not explain.
    AccessDenied,
    TargetUnavailable,
    Rejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileViewedGraphQlCode {
    Forbidden,
    Unauthorized,
    InsufficientScopes,
    NotFound,
    Unprocessable,
}

impl FileViewedGraphQlFailure {
    const UNCLASSIFIED: Self = Self {
        reason: FileViewedGraphQlReason::Rejected,
        code: None,
    };

    fn merge(self, other: Self) -> Self {
        use FileViewedGraphQlReason::{AccessDenied, Rejected, TargetUnavailable};
        let denied = |failure: Self| !matches!(failure.reason, TargetUnavailable | Rejected);
        Self {
            reason: if self.reason == other.reason {
                self.reason
            } else if denied(self) && denied(other) {
                AccessDenied
            } else {
                Rejected
            },
            code: self.code.filter(|_| self.code == other.code),
        }
    }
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
pub struct ViewerWritePost {
    pub command_id: u128,
    pub scope: ReadScope,
    pub origin: Origin,
    pub target: String,
    pub operation: &'static str,
    pub body: Vec<u8>,
}

pub type FileViewedPost = ViewerWritePost;

/// The original command after handing its POST to the transport. Keep this
/// value with that attempt and consume it once, including on transport loss.
pub struct FileViewedSubmission(Target);

/// A definite upstream denial with no raw GitHub error text.
#[derive(Debug, Eq, PartialEq)]
pub enum ViewerWriteRejection {
    HttpStatus(u16),
    RateLimited(RateLimit),
    GraphQlRejected,
    FileViewedGraphQl(FileViewedGraphQlFailure),
    MissingScope(ViewerScope),
}

pub type FileViewedRejection = ViewerWriteRejection;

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
    viewer: ViewerAuthority,
}

struct ViewerAuthority {
    viewer_id: u128,
    generation: DashboardGeneration,
    address: DashboardAddress,
    scope: ReadScope,
}

impl ViewerAuthority {
    fn capture(
        context: &mut ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<Self, ViewerWriteAdmissionError> {
        let viewer = Self {
            viewer_id: context.viewer_id,
            generation: context.dashboard.generation,
            address: context.viewer.address().clone(),
            scope: context.viewer.scope(),
        };
        viewer.check(context, reads)?;
        Ok(viewer)
    }

    fn check(
        &self,
        context: &mut ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), ViewerWriteAdmissionError> {
        if self.viewer_id != context.viewer_id
            || self.generation != context.dashboard.generation
            || self.scope != context.viewer.scope()
            || &self.address != context.viewer.address()
        {
            return Err(ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired));
        }
        context
            .viewer
            .synchronize_conversation(context.dashboard, reads)
            .map_err(ViewerWriteAdmissionError::StaleViewer)
    }
}

impl Target {
    fn check(
        &self,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), FileViewedPreflightError> {
        self.viewer.check(&mut context, reads)?;
        check_file(context.viewer, &self.command)
    }
}

impl From<ViewerWriteAdmissionError> for FileViewedPreflightError {
    fn from(error: ViewerWriteAdmissionError) -> Self {
        match error {
            ViewerWriteAdmissionError::DuplicateCommand => Self::DuplicateCommand,
            ViewerWriteAdmissionError::CapacityExceeded => Self::CapacityExceeded,
            ViewerWriteAdmissionError::StaleViewer(error) => Self::StaleViewer(error),
        }
    }
}

impl ViewerWrites {
    pub fn new(generation: DashboardGeneration) -> Self {
        Self {
            generation,
            commands: HashSet::new(),
            review_receipts: VecDeque::new(),
        }
    }

    /// Admits the ID once and requests a fresh GitHub revision for the selected
    /// file. The current catalog proves path membership. The account-private
    /// flag uses the issuing GitHub credential and upstream access checks.
    pub fn begin(
        &mut self,
        command: FileViewedCommand,
        mut context: FileViewedScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> FileViewedAdmission {
        let mut invalidated = Vec::new();
        let result = (|| {
            let viewer = self.check_command(command.id, &mut context, reads)?;
            check_file(context.viewer, &command)?;
            let target = Target { command, viewer };
            self.commands.insert(target.command.id);
            let (subscription, cancelled) =
                subscribe_write_revision(&target.viewer, endpoints, reads);
            invalidated = cancelled;
            let subscription = subscription.map_err(FileViewedPreflightError::Read)?;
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

    fn check_command(
        &self,
        id: u128,
        context: &mut ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<ViewerAuthority, ViewerWriteAdmissionError> {
        if self.generation != context.dashboard.generation {
            return Err(ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired));
        }
        if self.commands.contains(&id) {
            return Err(ViewerWriteAdmissionError::DuplicateCommand);
        }
        if self.commands.len() == WRITE_LIMIT {
            return Err(ViewerWriteAdmissionError::CapacityExceeded);
        }
        ViewerAuthority::capture(context, reads)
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
        complete_write_revision(
            &self.target.viewer,
            self.subscription,
            completion,
            &self.target.command.expected,
        )?;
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
        let envelope = match file_viewed_envelope(response) {
            Ok(data) => data,
            Err(MutationFailure::Rejected(error)) => {
                return FileViewedOutcome::Rejected(error);
            }
            Err(MutationFailure::Uncertain) => return uncertain,
        };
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
    matches_diff_file(viewer, &command.path, &command.expected)
        .then_some(())
        .ok_or(FileViewedPreflightError::TargetChanged)
}

fn matches_diff_file(viewer: &ViewerReads, path: &str, expected: &DiffRevision) -> bool {
    !expected.id.is_empty()
        && !expected.base.is_empty()
        && !expected.head.is_empty()
        && !path.is_empty()
        && viewer.diff_revision() == Some(expected)
        && viewer
            .catalog()
            .is_some_and(|catalog| &catalog.revision == expected && catalog.file(path).is_some())
}

fn subscribe_write_revision(
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
    reads: &mut ReadCoordinator<impl Clock, impl Transport>,
) -> (Result<Subscription, ReadError>, Vec<Completion>) {
    let request = preflight_request(endpoints, &viewer.address);
    let invalidated = reads.invalidate_authenticated(viewer.scope, |candidate| {
        candidate.operation == PREFLIGHT
            && candidate.kind == ReadKind::GraphQl
            && candidate.origin == request.origin
            && candidate.target == request.target
            && matches_address(candidate.body.as_deref(), &viewer.address)
    });
    (reads.subscribe(viewer.scope, request), invalidated)
}

enum DiffPreflightFailure {
    UnexpectedCompletion,
    Read(ReadError),
    GraphQlRejected(FileViewedGraphQlFailure),
    InvalidResponse,
    TargetChanged,
}

impl From<DiffPreflightFailure> for FileViewedPreflightError {
    fn from(error: DiffPreflightFailure) -> Self {
        match error {
            DiffPreflightFailure::UnexpectedCompletion => Self::UnexpectedCompletion,
            DiffPreflightFailure::Read(error) => Self::Read(error),
            DiffPreflightFailure::GraphQlRejected(reason) => Self::GraphQlRejected(reason),
            DiffPreflightFailure::InvalidResponse => Self::InvalidResponse,
            DiffPreflightFailure::TargetChanged => Self::TargetChanged,
        }
    }
}

fn complete_write_revision(
    viewer: &ViewerAuthority,
    subscription: Subscription,
    completion: Completion,
    expected: &DiffRevision,
) -> Result<(), DiffPreflightFailure> {
    if completion.scope != viewer.scope || completion.subscription != subscription {
        return Err(DiffPreflightFailure::UnexpectedCompletion);
    }
    let bytes = completion.result.map_err(DiffPreflightFailure::Read)?;
    let envelope =
        json::parse(&bytes, RESPONSE_LIMIT).map_err(|_| DiffPreflightFailure::InvalidResponse)?;
    match graph_ql_errors(&envelope, true) {
        Some(Errors::None) => {}
        Some(Errors::Rejected(reason)) => {
            return Err(DiffPreflightFailure::GraphQlRejected(reason));
        }
        Some(Errors::Ambiguous) => {
            let reason = common_viewed_graph_ql_reason(&envelope)
                .unwrap_or(FileViewedGraphQlFailure::UNCLASSIFIED);
            return Err(DiffPreflightFailure::GraphQlRejected(reason));
        }
        None => return Err(DiffPreflightFailure::InvalidResponse),
    }
    let data = envelope
        .get("data")
        .and_then(Value::as_object)
        .ok_or(DiffPreflightFailure::InvalidResponse)?;
    let revision = data
        .get("repository")
        .and_then(|repository| repository.get("pullRequest"));
    if !revision_matches(revision, expected).ok_or(DiffPreflightFailure::InvalidResponse)? {
        return Err(DiffPreflightFailure::TargetChanged);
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
        scope: target.viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation: MUTATION,
        body: body.into_bytes(),
    }
}

enum MutationFailure {
    Rejected(ViewerWriteRejection),
    Uncertain,
}

fn mutation_envelope(
    response: Result<Response, TransportFailure>,
) -> Result<Value, MutationFailure> {
    let (envelope, errors) = mutation_response(response, false)?;
    match errors {
        Errors::None => Ok(envelope),
        Errors::Rejected(_) => Err(MutationFailure::Rejected(
            ViewerWriteRejection::GraphQlRejected,
        )),
        Errors::Ambiguous => Err(MutationFailure::Uncertain),
    }
}

fn file_viewed_envelope(
    response: Result<Response, TransportFailure>,
) -> Result<Value, MutationFailure> {
    let (envelope, errors) = mutation_response(response, true)?;
    match errors {
        Errors::None => Ok(envelope),
        Errors::Rejected(reason)
            if envelope.get("data").is_none_or(|data| {
                data.is_null()
                    || data.as_object().is_some_and(|object| object.is_empty())
                    || data.get("action").is_some_and(Value::is_null)
            }) =>
        {
            Err(MutationFailure::Rejected(
                ViewerWriteRejection::FileViewedGraphQl(reason),
            ))
        }
        _ => Err(MutationFailure::Uncertain),
    }
}

fn mutation_response(
    response: Result<Response, TransportFailure>,
    allow_extension_codes: bool,
) -> Result<(Value, Errors), MutationFailure> {
    if let Ok(response) = &response
        && may_have_applied(response, allow_extension_codes)
    {
        return Err(MutationFailure::Uncertain);
    }
    let response = write_response(response)?;
    let envelope =
        json::parse(&response.body, RESPONSE_LIMIT).map_err(|_| MutationFailure::Uncertain)?;
    let errors =
        graph_ql_errors(&envelope, allow_extension_codes).ok_or(MutationFailure::Uncertain)?;
    Ok((envelope, errors))
}

/// A successful answer with both data and an error, also a rate limit, does not say that nothing
/// happened. A rejection would invite the user to send the change again.
fn may_have_applied(response: &Response, allow_extension_codes: bool) -> bool {
    if !(200..=299).contains(&response.status) {
        return false;
    }
    let Ok(envelope) = json::parse(&response.body, RESPONSE_LIMIT) else {
        return false;
    };
    let data = envelope.get("data").and_then(Value::as_object);
    data.is_some_and(|data| data.iter().any(|(_, member)| !member.is_null()))
        && (response.rate_limit.is_some()
            || !matches!(
                graph_ql_errors(&envelope, allow_extension_codes),
                Some(Errors::None)
            ))
}

fn write_response(
    response: Result<Response, TransportFailure>,
) -> Result<Response, MutationFailure> {
    let response = response.map_err(|_| MutationFailure::Uncertain)?;
    let rejected = MutationFailure::Rejected;
    if let Some(limit) = response.rate_limit {
        return Err(rejected(ViewerWriteRejection::RateLimited(limit)));
    }
    match response.status {
        408 | 500..=599 => return Err(MutationFailure::Uncertain),
        200..=299 => {}
        status => return Err(rejected(ViewerWriteRejection::HttpStatus(status))),
    }
    Ok(response)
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
    Rejected(FileViewedGraphQlFailure),
    Ambiguous,
}

fn graph_ql_errors(envelope: &Value, allow_extension_codes: bool) -> Option<Errors> {
    envelope.as_object()?;
    let errors = match envelope.get("errors") {
        None | Some(Value::Null) => return Some(Errors::None),
        Some(errors) => errors.as_array()?,
    };
    let mut common: Option<FileViewedGraphQlFailure> = None;
    for error in errors {
        if error.get("message")?.as_str()?.trim().is_empty() {
            continue;
        }
        let top_level = match error.get("path") {
            None | Some(Value::Null) => true,
            Some(path) => path.as_array().is_some_and(|path| path.len() <= 1),
        };
        if !top_level {
            return Some(Errors::Ambiguous);
        }
        let Some(reason) = graph_ql_reason(error, allow_extension_codes) else {
            return Some(Errors::Ambiguous);
        };
        common = Some(common.map_or(reason, |previous| previous.merge(reason)));
    }
    Some(common.map_or(Errors::None, Errors::Rejected))
}

fn graph_ql_reason(error: &Value, allow_extension_codes: bool) -> Option<FileViewedGraphQlFailure> {
    let code = error.get("type").and_then(Value::as_str).or_else(|| {
        if allow_extension_codes {
            error.get("extensions")?.get("code")?.as_str()
        } else {
            None
        }
    })?;
    let (reason, code) = match code {
        "FORBIDDEN" => (denial_reason(error), FileViewedGraphQlCode::Forbidden),
        "UNAUTHORIZED" => (denial_reason(error), FileViewedGraphQlCode::Unauthorized),
        "INSUFFICIENT_SCOPES" => (
            denial_reason(error),
            FileViewedGraphQlCode::InsufficientScopes,
        ),
        "NOT_FOUND" => (
            FileViewedGraphQlReason::TargetUnavailable,
            FileViewedGraphQlCode::NotFound,
        ),
        "UNPROCESSABLE" => (
            FileViewedGraphQlReason::Rejected,
            FileViewedGraphQlCode::Unprocessable,
        ),
        _ => return None,
    };
    Some(FileViewedGraphQlFailure {
        reason,
        code: Some(code),
    })
}

fn denial_reason(error: &Value) -> FileViewedGraphQlReason {
    let flag = |name| {
        error
            .get("extensions")
            .and_then(|extensions| extensions.get(name))
            .and_then(Value::as_bool)
            == Some(true)
    };
    if flag("saml_failure") {
        FileViewedGraphQlReason::SamlRequired
    } else if flag("ip_allow_list_failure") {
        FileViewedGraphQlReason::IpNotAllowed
    } else if error
        .get("message")
        .and_then(Value::as_str)
        .is_some_and(crate::denial::Denial::is_oauth_app_restriction)
    {
        FileViewedGraphQlReason::OAuthAppRestricted
    } else {
        FileViewedGraphQlReason::AccessDenied
    }
}

fn common_viewed_graph_ql_reason(envelope: &Value) -> Option<FileViewedGraphQlFailure> {
    let mut errors = envelope.get("errors")?.as_array()?.iter();
    let first = graph_ql_reason(errors.next()?, true)?;
    errors.try_fold(first, |common, error| {
        Some(common.merge(graph_ql_reason(error, true)?))
    })
}
