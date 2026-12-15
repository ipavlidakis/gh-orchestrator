mod confirmation;

pub use confirmation::{
    ReviewAnnotationsRead, ReviewConfirmation, ReviewConfirmationNext, ReviewRecentRead,
};

use super::{
    DiffLineSelection, MutationFailure, ViewerAuthority, ViewerWriteAdmissionError,
    ViewerWritePost, ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, is_blank,
    is_swift_whitespace, matches_diff_file, mutation_envelope, mutation_uuid,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::{
    Clock, Completion, Origin, ReadCoordinator, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{
    DiffRevision, ViewerActivity, ViewerEndpoints, ViewerReadError, ViewerReads, comment_fields,
    decode_activity, field, matches_graphql_variables, matches_pull_request, object, optional,
    pull_request, string,
};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::SystemTime;

const PREFLIGHT: &str = "pullRequestReviewPreflight";
const PREFLIGHT_FIELDS: &str = "id baseRefOid headRefOid state isArchived locked viewerDidAuthor
repository { viewerPermission }
reviews(last: 20) { nodes { id } }";
const REVIEW_FIELDS: &str = concat!(
    "__typename ",
    comment_fields!(),
    " submittedAt viewerDidAuthor state\nreviewedCommit: commit { oid }\ncomments { totalCount }"
);
const ANNOTATION_LIMIT: usize = 100;
const RECEIPT_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReviewEvent {
    Comment,
    Approve,
    RequestChanges,
}

impl ReviewEvent {
    fn github_name(self) -> &'static str {
        match self {
            Self::Comment => "COMMENT",
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
        }
    }

    fn submitted_state(self) -> &'static str {
        match self {
            Self::Comment => "COMMENTED",
            Self::Approve => "APPROVED",
            Self::RequestChanges => "CHANGES_REQUESTED",
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ReviewAnnotation {
    pub selection: DiffLineSelection,
    pub body: String,
}

pub struct ReviewRequest {
    pub revision: DiffRevision,
    pub event: ReviewEvent,
    pub body: String,
    pub annotations: Vec<ReviewAnnotation>,
}

impl ReviewRequest {
    fn has_required_content(&self) -> bool {
        if self.annotations.len() > ANNOTATION_LIMIT
            || self
                .annotations
                .iter()
                .any(|annotation| is_blank(&annotation.body))
        {
            return false;
        }
        match self.event {
            ReviewEvent::Comment => !is_blank(&self.body) || !self.annotations.is_empty(),
            ReviewEvent::Approve => true,
            ReviewEvent::RequestChanges => !is_blank(&self.body),
        }
    }

    fn check_revision(&self, viewer: &ViewerReads) -> Result<(), ReviewFailure> {
        let revision = &self.revision;
        if revision.id.is_empty()
            || revision.base.is_empty()
            || revision.head.is_empty()
            || (viewer.diff_revision() != Some(revision)
                && viewer.loaded_summary_revision() != Some(revision))
            || self
                .annotations
                .iter()
                .any(|annotation| !matches_diff_file(viewer, annotation.selection.path(), revision))
        {
            return Err(ReviewFailure::StaleRevision);
        }
        Ok(())
    }
}

/// A formal review and a fresh client mutation UUID, separate from the command ID.
pub struct ReviewCommand {
    pub id: u128,
    pub mutation_id: u128,
    pub request: ReviewRequest,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ReviewFailure {
    Admission(ViewerWriteAdmissionError),
    InvalidContent,
    StaleRevision,
    Closed,
    Archived,
    Locked,
    OwnPullRequest,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

pub struct ReviewAdmission {
    pub preflight: Result<ReviewPreflight, ReviewFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct ReviewPreflight {
    viewer: ViewerAuthority,
    command: ReviewCommand,
    token: String,
    subscription: Subscription,
    post: ViewerWritePost,
}

pub struct ReviewSubmission {
    attempt: Arc<Attempt>,
    token: String,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ReviewOutcome {
    Confirmed(Arc<ViewerActivity>),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Attempt {
    command_id: u128,
    viewer: ViewerAuthority,
    request: ReviewRequest,
    known_ids: HashSet<String>,
    started: SystemTime,
    origin: Origin,
    graphql_target: String,
}

impl Attempt {
    fn matches_endpoints(&self, endpoints: &ViewerEndpoints) -> bool {
        self.origin == endpoints.graphql_origin && self.graphql_target == endpoints.graphql_target
    }
}

pub(super) struct Receipt {
    attempt: Arc<Attempt>,
    confirmed: Option<Arc<ViewerActivity>>,
}

impl ViewerWrites {
    /// Validates content and fetches fresh review permissions for the issued revision.
    pub fn begin_review(
        &mut self,
        command: ReviewCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ReviewAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            if !command.request.has_required_content() {
                return Err(ReviewFailure::InvalidContent);
            }
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(ReviewFailure::Admission)?;
            command.request.check_revision(context.viewer)?;
            self.commands.insert(command.id);
            let (subscription, cancelled) =
                subscribe(&viewer, endpoints, PREFLIGHT, PREFLIGHT_FIELDS, reads);
            invalidated = cancelled;
            let subscription = subscription?;
            let token = mutation_uuid(command.mutation_id);
            let post = mutation_request(&command, &token, &viewer, endpoints);
            Ok(ReviewPreflight {
                viewer,
                command,
                token,
                subscription,
                post,
            })
        })();
        ReviewAdmission {
            preflight,
            invalidated,
        }
    }

    /// Completes the single POST and records its result on the original viewer.
    /// Supply the host's Unicode NFC mapping for Swift equality.
    pub fn finish_review(
        &mut self,
        submission: ReviewSubmission,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> ReviewOutcome {
        let attempt = submission.attempt;
        let uncertain = ReviewOutcome::Uncertain {
            command_id: attempt.command_id,
        };
        if self.generation != attempt.viewer.generation
            || !self.commands.contains(&attempt.command_id)
            || attempt.viewer.check(&mut context, reads).is_err()
        {
            return uncertain;
        }
        let confirmed = match mutation_envelope(response) {
            Ok(envelope) => decode_ack(&envelope, &submission.token, fields)
                .filter(|result| result.matches(&attempt.request, normalize))
                .map(|result| Arc::new(result.activity)),
            Err(MutationFailure::Rejected(error)) => return ReviewOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => None,
        };
        if self.review_receipts.len() == RECEIPT_LIMIT {
            self.review_receipts.pop_front();
        }
        self.review_receipts.push_back(Receipt {
            attempt,
            confirmed: confirmed.clone(),
        });
        confirmed.map_or(uncertain, |review| {
            context.viewer.record_conversation_review(&review.id);
            ReviewOutcome::Confirmed(review)
        })
    }
}

impl ReviewPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Capture the host's current wall time immediately before handing off the POST.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        started: SystemTime,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<ReviewSubmission, ReviewFailure> {
        self.viewer
            .check(&mut context, reads)
            .map_err(ReviewFailure::Admission)?;
        self.command.request.check_revision(context.viewer)?;
        let bytes = complete_read(&self.viewer, self.subscription, completion)?;
        let current = pull_request(&bytes, decode_preflight).map_err(ReviewFailure::Read)?;
        current.check(&self.command.request)?;
        let attempt = Arc::new(Attempt {
            command_id: self.command.id,
            viewer: self.viewer,
            request: self.command.request,
            known_ids: current.known_ids,
            started,
            origin: self.post.origin.clone(),
            graphql_target: self.post.target.clone(),
        });
        send(self.post);
        Ok(ReviewSubmission {
            attempt,
            token: self.token,
        })
    }
}

struct Preflight {
    revision: DiffRevision,
    state: String,
    archived: Option<bool>,
    locked: bool,
    authored: bool,
    permission: Option<String>,
    known_ids: HashSet<String>,
}

impl Preflight {
    fn check(&self, request: &ReviewRequest) -> Result<(), ReviewFailure> {
        if self.revision != request.revision {
            return Err(ReviewFailure::StaleRevision);
        }
        if self.state != "OPEN" {
            return Err(ReviewFailure::Closed);
        }
        if self.archived == Some(true) {
            return Err(ReviewFailure::Archived);
        }
        if self.locked
            && !matches!(
                self.permission.as_deref(),
                Some("WRITE" | "MAINTAIN" | "ADMIN")
            )
        {
            return Err(ReviewFailure::Locked);
        }
        if request.event != ReviewEvent::Comment && self.authored {
            return Err(ReviewFailure::OwnPullRequest);
        }
        Ok(())
    }
}

fn decode_preflight(pr: &Value) -> Result<Preflight, ViewerReadError> {
    let repository = field(pr, "repository", object)?;
    Ok(Preflight {
        revision: DiffRevision {
            id: field(pr, "id", string)?,
            base: field(pr, "baseRefOid", string)?,
            head: field(pr, "headRefOid", string)?,
        },
        state: field(pr, "state", string)?,
        archived: optional(pr, "isArchived", Value::as_bool)?,
        locked: field(pr, "locked", Value::as_bool)?,
        authored: field(pr, "viewerDidAuthor", Value::as_bool)?,
        permission: optional(repository, "viewerPermission", string)?,
        known_ids: review_nodes(pr)?
            .iter()
            .filter(|node| !node.is_null())
            .map(|node| field(node, "id", string))
            .collect::<Result<_, _>>()?,
    })
}

fn review_nodes(pr: &Value) -> Result<&[Value], ViewerReadError> {
    let Some(connection) = optional(pr, "reviews", object)? else {
        return Ok(&[]);
    };
    let nodes = optional(connection, "nodes", Value::as_array)?.unwrap_or_default();
    if nodes.len() > 20 {
        return Err(ViewerReadError::InvalidField("nodes"));
    }
    Ok(nodes)
}

struct ReviewEvidence {
    activity: ViewerActivity,
    head: Option<String>,
    submitted_at: Option<SystemTime>,
}

impl ReviewEvidence {
    fn decode(value: &Value, fields: &impl DetailFields) -> Result<Self, ViewerReadError> {
        Ok(Self {
            activity: decode_activity(value, fields)?,
            head: optional(value, "reviewedCommit", object)?
                .map(|commit| field(commit, "oid", string))
                .transpose()?,
            submitted_at: optional(value, "submittedAt", |time| fields.date(time.as_str()?))?,
        })
    }

    fn matches(&self, request: &ReviewRequest, normalize: &impl Fn(&str) -> String) -> bool {
        !self.activity.id.is_empty()
            && self.activity.kind == "PullRequestReview"
            && self.activity.viewer_did_author == Some(true)
            && self.activity.state.as_deref() == Some(request.event.submitted_state())
            && self.head.as_deref() == Some(request.revision.head.as_str())
            && self.activity.review_comment_count == Some(request.annotations.len() as i64)
            && self.submitted_at.is_some()
            && normalize(self.activity.body.trim_matches(is_swift_whitespace))
                == normalize(request.body.trim_matches(is_swift_whitespace))
    }
}

fn decode_ack(envelope: &Value, token: &str, fields: &impl DetailFields) -> Option<ReviewEvidence> {
    let payload = envelope.get("data")?.get("addPullRequestReview")?;
    if payload.get("clientMutationId")?.as_str()? != token {
        return None;
    }
    ReviewEvidence::decode(payload.get("pullRequestReview")?, fields).ok()
}

fn subscribe(
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
    operation: &'static str,
    fields: &str,
    reads: &mut ReadCoordinator<impl Clock, impl Transport>,
) -> (Result<Subscription, ReviewFailure>, Vec<Completion>) {
    let request = endpoints.graphql(&viewer.address, None, operation, fields);
    let invalidated = reads.invalidate_authenticated(viewer.scope, |candidate| {
        candidate.origin == request.origin
            && candidate.target == request.target
            && matches_graphql_variables(candidate, operation, |variables| {
                matches_pull_request(variables, &viewer.address)
            })
    });
    let subscription = reads
        .subscribe(viewer.scope, request)
        .map_err(|error| ReviewFailure::Read(ViewerReadError::Read(error)));
    (subscription, invalidated)
}

fn complete_read(
    viewer: &ViewerAuthority,
    subscription: Subscription,
    completion: Completion,
) -> Result<Arc<[u8]>, ReviewFailure> {
    if completion.scope != viewer.scope || completion.subscription != subscription {
        return Err(ReviewFailure::UnexpectedCompletion);
    }
    completion
        .result
        .map_err(|error| ReviewFailure::Read(ViewerReadError::Read(error)))
}

fn mutation_request(
    command: &ReviewCommand,
    token: &str,
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
) -> ViewerWritePost {
    let query = format!(
        "mutation SubmitPullRequestReview($input: AddPullRequestReviewInput!) {{\n  addPullRequestReview(input: $input) {{ clientMutationId pullRequestReview {{ {REVIEW_FIELDS} }} }}\n}}"
    );
    let request = &command.request;
    let mut body = graphql_body(&query);
    body.push_str("\"input\":{");
    if !request.body.is_empty() {
        body.push_str("\"body\":");
        append_json_string(&mut body, &request.body);
        body.push(',');
    }
    body.push_str("\"clientMutationId\":");
    append_json_string(&mut body, token);
    body.push_str(",\"commitOID\":");
    append_json_string(&mut body, &request.revision.head);
    body.push_str(",\"event\":");
    append_json_string(&mut body, request.event.github_name());
    body.push_str(",\"pullRequestId\":");
    append_json_string(&mut body, &request.revision.id);
    if !request.annotations.is_empty() {
        body.push_str(",\"threads\":[");
        for (index, annotation) in request.annotations.iter().enumerate() {
            if index != 0 {
                body.push(',');
            }
            annotation
                .selection
                .append_review_thread(&mut body, &annotation.body);
        }
        body.push(']');
    }
    body.push_str("}}}");
    ViewerWritePost {
        command_id: command.id,
        scope: viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation: "submitPullRequestReview",
        body: body.into_bytes(),
    }
}
