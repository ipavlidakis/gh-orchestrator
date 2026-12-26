use super::{
    CommentConfirmation, CommentCreateOutcome, DiffPreflightFailure, MutationFailure,
    ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost, ViewerWriteScope, ViewerWrites,
    complete_write_revision, graphql_body, is_blank, matches_diff_file, mutation_envelope,
    subscribe_write_revision, write_response,
};
use crate::dashboard_details::DetailFields;
use crate::json::{self, Value, append_json_string};
use crate::reads::{
    Clock, Completion, ReadCoordinator, ReadError, Response, Subscription, Transport,
    TransportFailure,
};
use crate::viewer::{
    DiffRevision, ViewerComment, ViewerCommentKind, ViewerEndpoints, ViewerError, ViewerReadError,
    ViewerReads, ViewerReviewThread, decode_comment, decode_threads, matches_graphql_variables,
    matches_pull_request, pull_request,
};

const RECENT_THREADS: &str = "recentPullRequestReviewThreads";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DiffSide {
    Left,
    Right,
}

impl DiffSide {
    pub(super) fn from_github_name(value: &str) -> Option<Self> {
        match value {
            "LEFT" => Some(Self::Left),
            "RIGHT" => Some(Self::Right),
            _ => None,
        }
    }

    pub(super) fn github_name(self) -> &'static str {
        match self {
            Self::Left => "LEFT",
            Self::Right => "RIGHT",
        }
    }
}

/// A validated single line or range on one or both sides of the diff.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DiffLineSelection {
    path: String,
    start: i64,
    end: i64,
    start_side: DiffSide,
    end_side: DiffSide,
}

impl DiffLineSelection {
    pub(super) fn path(&self) -> &str {
        &self.path
    }

    pub(super) fn normalize_path(&mut self, normalize: &impl Fn(&str) -> String) {
        self.path = normalize(&self.path);
    }

    pub fn new(
        path: String,
        start: i64,
        end: i64,
        start_side: DiffSide,
        end_side: DiffSide,
    ) -> Option<Self> {
        if path.is_empty() || start <= 0 || end <= 0 || (start_side == end_side && end < start) {
            return None;
        }
        Some(Self {
            path,
            start,
            end,
            start_side,
            end_side,
        })
    }

    pub fn is_range(&self) -> bool {
        self.start != self.end || self.start_side != self.end_side
    }

    fn matches_thread(&self, thread: &ViewerReviewThread) -> bool {
        thread.line.or(thread.original_line) == Some(self.end)
            && thread.diff_side.as_deref() == Some(self.end_side.github_name())
            && (!self.is_range()
                || (thread.start_line == Some(self.start)
                    && thread.start_diff_side.as_deref() == Some(self.start_side.github_name())))
    }

    pub(super) fn append_review_thread(&self, json: &mut String, body: &str) {
        json.push_str("{\"body\":");
        append_json_string(json, body);
        json.push_str(",\"line\":");
        json.push_str(&self.end.to_string());
        json.push_str(",\"path\":");
        append_json_string(json, &self.path);
        json.push_str(",\"side\":");
        append_json_string(json, self.end_side.github_name());
        if self.is_range() {
            json.push_str(",\"startLine\":");
            json.push_str(&self.start.to_string());
            json.push_str(",\"startSide\":");
            append_json_string(json, self.start_side.github_name());
        }
        json.push('}');
    }
}

pub struct LineCommentCommand {
    pub id: u128,
    pub selection: DiffLineSelection,
    pub body: String,
    pub expected: DiffRevision,
}

/// Target of an immediately published review comment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiffCommentLocation {
    Line(DiffLineSelection),
    File(String),
}

impl DiffCommentLocation {
    fn path(&self) -> &str {
        match self {
            Self::Line(selection) => selection.path(),
            Self::File(path) => path,
        }
    }

    fn matches_thread(&self, thread: &ViewerReviewThread) -> bool {
        match self {
            Self::Line(selection) => selection.matches_thread(thread),
            Self::File(_) => thread.subject_type.as_deref() == Some("FILE"),
        }
    }
}

pub struct DiffCommentCommand {
    pub id: u128,
    pub location: DiffCommentLocation,
    pub body: String,
    pub expected: DiffRevision,
}

impl From<LineCommentCommand> for DiffCommentCommand {
    fn from(command: LineCommentCommand) -> Self {
        Self {
            id: command.id,
            location: DiffCommentLocation::Line(command.selection),
            body: command.body,
            expected: command.expected,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum LineCommentFailure {
    Admission(ViewerWriteAdmissionError),
    BlankBody,
    TargetChanged,
    UnexpectedCompletion,
    GraphQlRejected,
    InvalidResponse,
    Read(ReadError),
    Recent(ViewerReadError),
}

impl From<DiffPreflightFailure> for LineCommentFailure {
    fn from(error: DiffPreflightFailure) -> Self {
        match error {
            DiffPreflightFailure::UnexpectedCompletion => Self::UnexpectedCompletion,
            DiffPreflightFailure::Read(error) => Self::Read(error),
            DiffPreflightFailure::GraphQlRejected(_) => Self::GraphQlRejected,
            DiffPreflightFailure::InvalidResponse => Self::InvalidResponse,
            DiffPreflightFailure::TargetChanged => Self::TargetChanged,
        }
    }
}

pub struct LineCommentAdmission {
    pub preflight: Result<LineCommentPreflight, LineCommentFailure>,
    pub invalidated: Vec<Completion>,
}

struct LineTarget {
    viewer: ViewerAuthority,
    location: DiffCommentLocation,
    expected: DiffRevision,
}

impl LineTarget {
    fn check(
        &self,
        context: &mut ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), LineCommentFailure> {
        self.viewer
            .check(context, reads)
            .map_err(LineCommentFailure::Admission)?;
        check_diff(context.viewer, &self.location, &self.expected)
    }
}

pub struct LineCommentPreflight {
    target: LineTarget,
    subscription: Subscription,
    post: ViewerWritePost,
}

pub struct LineCommentSubmission {
    target: LineTarget,
    command_id: u128,
}

pub struct LineConfirmationAdmission {
    pub read: Result<LineConfirmationRead, LineCommentFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct LineConfirmationRead {
    target: LineTarget,
    confirmation: CommentConfirmation,
    subscription: Subscription,
}

impl ViewerWrites {
    /// Validates the selected file and subscribes the shared fresh diff preflight.
    pub fn begin_line_comment(
        &mut self,
        command: LineCommentCommand,
        context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LineCommentAdmission {
        self.begin_diff_comment(command.into(), context, endpoints, reads)
    }

    /// Validates the location and starts the shared fresh diff preflight.
    pub fn begin_diff_comment(
        &mut self,
        command: DiffCommentCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LineCommentAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(LineCommentFailure::Admission)?;
            if is_blank(&command.body) {
                return Err(LineCommentFailure::BlankBody);
            }
            check_diff(context.viewer, &command.location, &command.expected)?;
            let post = match &command.location {
                DiffCommentLocation::Line(selection) => {
                    mutation_request(&command, selection, &viewer, endpoints)
                }
                DiffCommentLocation::File(path) => {
                    file_comment_request(&command, path, &viewer, endpoints)
                }
            };
            self.commands.insert(command.id);
            let (subscription, cancelled) = subscribe_write_revision(&viewer, endpoints, reads);
            invalidated = cancelled;
            let subscription = subscription.map_err(LineCommentFailure::Read)?;
            let target = LineTarget {
                viewer,
                location: command.location,
                expected: command.expected,
            };
            Ok(LineCommentPreflight {
                target,
                subscription,
                post,
            })
        })();
        LineCommentAdmission {
            preflight,
            invalidated,
        }
    }

    /// Fetches recent thread starts for the original selection and revision.
    /// The caller retains that revision with the pending attempt.
    pub fn begin_line_confirmation(
        &self,
        selection: DiffLineSelection,
        expected: DiffRevision,
        confirmation: CommentConfirmation,
        context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LineConfirmationAdmission {
        self.begin_diff_confirmation(
            DiffCommentLocation::Line(selection),
            expected,
            confirmation,
            context,
            endpoints,
            reads,
        )
    }

    /// Reads candidate thread starts for the original location and revision.
    pub fn begin_diff_confirmation(
        &self,
        location: DiffCommentLocation,
        expected: DiffRevision,
        confirmation: CommentConfirmation,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LineConfirmationAdmission {
        let mut invalidated = Vec::new();
        let read = (|| {
            if self.generation != context.dashboard.generation {
                return Err(LineCommentFailure::Admission(
                    ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired),
                ));
            }
            let viewer = ViewerAuthority::capture(&mut context, reads)
                .map_err(LineCommentFailure::Admission)?;
            check_diff(context.viewer, &location, &expected)?;
            let fragment = ViewerCommentKind::Review.fields();
            let (revision, subject) = match location {
                DiffCommentLocation::Line(_) => ("", ""),
                DiffCommentLocation::File(_) => ("id baseRefOid headRefOid ", "subjectType "),
            };
            let fields = format!(
                "{revision}reviewThreads(last: 25) {{\n  pageInfo {{ hasNextPage endCursor }}\n  nodes {{ id path {subject}line diffSide startLine startDiffSide originalLine isResolved isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve comments(first: 1) {{\n    pageInfo {{ hasNextPage endCursor }}\n    nodes {{ {fragment} }}\n  }} }}\n}}"
            );
            let request = endpoints.graphql(&viewer.address, None, RECENT_THREADS, &fields);
            invalidated = reads.invalidate_authenticated(viewer.scope, |candidate| {
                candidate.origin == request.origin
                    && candidate.target == request.target
                    && matches_graphql_variables(candidate, RECENT_THREADS, |variables| {
                        matches_pull_request(variables, &viewer.address)
                    })
            });
            let subscription = reads
                .subscribe(viewer.scope, request)
                .map_err(LineCommentFailure::Read)?;
            let target = LineTarget {
                viewer,
                location,
                expected,
            };
            Ok(LineConfirmationRead {
                target,
                confirmation,
                subscription,
            })
        })();
        LineConfirmationAdmission { read, invalidated }
    }
}

impl LineCommentPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Hands off one mutation on the fresh, exact diff revision.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<LineCommentSubmission, LineCommentFailure> {
        self.target.check(&mut context, reads)?;
        complete_write_revision(
            &self.target.viewer,
            self.subscription,
            completion,
            &self.target.expected,
        )?;
        let sent = LineCommentSubmission {
            target: self.target,
            command_id: self.post.command_id,
        };
        send(self.post);
        Ok(sent)
    }
}

impl LineCommentSubmission {
    /// Confirms a typed comment in the COMMENTED review on the live viewer.
    /// A lost reply leaves the explicit recent-thread confirmation to the app.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> CommentCreateOutcome {
        let uncertain = CommentCreateOutcome::Uncertain {
            command_id: self.command_id,
        };
        if self.target.check(&mut context, reads).is_err() {
            return uncertain;
        }
        let acknowledgement = match &self.target.location {
            DiffCommentLocation::Line(_) => {
                mutation_envelope(response).map(|value| decode_ack(&value, fields))
            }
            DiffCommentLocation::File(path) => {
                file_comment_ack(response, path, &self.target.expected, fields)
            }
        };
        match acknowledgement {
            Ok(comment) => comment.map_or(uncertain, |comment| {
                CommentCreateOutcome::Confirmed(Box::new(comment))
            }),
            Err(MutationFailure::Rejected(error)) => CommentCreateOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => uncertain,
        }
    }
}

impl LineConfirmationRead {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Matches the exact endpoint and, for ranges, the start coordinate.
    /// Use the host's Unicode NFC mapping for Swift equality of paths and IDs.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> Result<Option<ViewerComment>, LineCommentFailure> {
        self.target.check(&mut context, reads)?;
        if completion.scope != self.target.viewer.scope
            || completion.subscription != self.subscription
        {
            return Err(LineCommentFailure::UnexpectedCompletion);
        }
        let bytes = completion.result.map_err(LineCommentFailure::Read)?;
        let location = &self.target.location;
        let page = pull_request(&bytes, |pr| {
            if matches!(location, DiffCommentLocation::File(_))
                && super::revision_matches(Some(pr), &self.target.expected) != Some(true)
            {
                return Ok(None);
            }
            decode_threads(pr, fields).map(Some)
        })
        .map_err(LineCommentFailure::Recent)?
        .ok_or(LineCommentFailure::TargetChanged)?;
        let path = normalize(location.path());
        let comments = page
            .nodes
            .into_iter()
            .filter(|thread| location.matches_thread(thread) && normalize(&thread.path) == path)
            .flat_map(|thread| thread.comments.nodes)
            .collect();
        Ok(self.confirmation.find_match(comments, normalize))
    }
}

fn check_diff(
    viewer: &ViewerReads,
    location: &DiffCommentLocation,
    expected: &DiffRevision,
) -> Result<(), LineCommentFailure> {
    matches_diff_file(viewer, location.path(), expected)
        .then_some(())
        .ok_or(LineCommentFailure::TargetChanged)
}

fn decode_ack(envelope: &Value, fields: &impl DetailFields) -> Option<ViewerComment> {
    let review = envelope
        .get("data")?
        .get("addPullRequestReview")?
        .get("pullRequestReview")?;
    if review.get("state")?.as_str()? != "COMMENTED" {
        return None;
    }
    let nodes = review.get("comments")?.get("nodes")?.as_array()?;
    let mut comments = nodes.iter().map(|node| decode_comment(node, fields));
    let first = comments.next()?.ok()?;
    comments.all(|comment| comment.is_ok()).then_some(first)
}

fn mutation_request(
    command: &DiffCommentCommand,
    selection: &DiffLineSelection,
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
) -> ViewerWritePost {
    let fields = ViewerCommentKind::Review.fields();
    let query = format!(
        "mutation PRDiffComment($input: AddPullRequestReviewInput!) {{\n  addPullRequestReview(input: $input) {{ pullRequestReview {{ state comments(first: 1) {{ nodes {{ {fields} }} }} }} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"input\":{\"commitOID\":");
    append_json_string(&mut body, &command.expected.head);
    body.push_str(",\"event\":\"COMMENT\",\"pullRequestId\":");
    append_json_string(&mut body, &command.expected.id);
    body.push_str(",\"threads\":[");
    selection.append_review_thread(&mut body, &command.body);
    body.push_str("]}}}");
    ViewerWritePost {
        command_id: command.id,
        scope: viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation: "addPullRequestLineComment",
        body: body.into_bytes(),
    }
}

fn file_comment_request(
    command: &DiffCommentCommand,
    path: &str,
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
) -> ViewerWritePost {
    let mut body = String::from("{\"body\":");
    append_json_string(&mut body, &command.body);
    body.push_str(",\"commit_id\":");
    append_json_string(&mut body, &command.expected.head);
    body.push_str(",\"path\":");
    append_json_string(&mut body, path);
    body.push_str(",\"subject_type\":\"file\"}");
    ViewerWritePost {
        command_id: command.id,
        scope: viewer.scope,
        origin: endpoints.rest_origin.clone(),
        target: endpoints.file_comment_target(&viewer.address),
        operation: "addPullRequestFileComment",
        body: body.into_bytes(),
    }
}

fn file_comment_ack(
    response: Result<Response, TransportFailure>,
    path: &str,
    expected: &DiffRevision,
    fields: &impl DetailFields,
) -> Result<Option<ViewerComment>, MutationFailure> {
    let response = write_response(response)?;
    if response.status != 201 {
        return Ok(None);
    }
    let value = json::parse(&response.body, super::RESPONSE_LIMIT)
        .map_err(|_| MutationFailure::Uncertain)?;
    let text = |name| value.get(name)?.as_str();
    let comment = (|| {
        if text("path")? != path || text("commit_id")? != expected.head {
            return None;
        }
        let id = text("node_id")?;
        if id.is_empty() {
            return None;
        }
        Some(ViewerComment {
            id: id.into(),
            body: text("body")?.into(),
            body_html: None,
            url: fields.url(text("html_url")?)?,
            created_at: fields.date(text("created_at")?)?,
            author: None,
            review_id: None,
            pull_request_id: Some(expected.id.clone()),
            viewer_did_author: Some(true),
            viewer_can_delete: None,
            viewer_can_update: None,
            last_edited_at: None,
            viewer_can_react: None,
            reaction_groups: None,
        })
    })();
    Ok(comment)
}
