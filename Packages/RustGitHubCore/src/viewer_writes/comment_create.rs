use super::{
    MutationFailure, ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, mutation_envelope,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::{
    Clock, Completion, ReadCoordinator, ReadRequest, Response, Subscription, Transport,
    TransportFailure,
};
use crate::viewer::{
    ViewerComment, ViewerCommentKind, ViewerEndpoints, ViewerError, ViewerReadError, ViewerReads,
    ViewerThreadReference, decode_comment, graphql_data, matches_graphql_variables,
    matches_pull_request, pull_request,
};
use std::collections::HashSet;
use std::time::{Duration, SystemTime};

const RECENT_COMMENTS: &str = "recentPullRequestComments";
const RECENT_REPLIES: &str = "recentReviewThreadReplies";
const RECENT_LIMIT: usize = 50;

/// A comment's loaded PR node or the reference issued for its review thread.
pub enum CommentCreateTarget {
    PullRequest(String),
    Thread(ViewerThreadReference),
}

/// The immutable ID and Markdown for one submission.
pub struct CommentCreateCommand {
    pub id: u128,
    pub target: CommentCreateTarget,
    pub body: String,
}

#[derive(Debug, Eq, PartialEq)]
pub enum CommentCreateFailure {
    Admission(ViewerWriteAdmissionError),
    TargetChanged,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

pub struct CommentCreateSubmission {
    viewer: ViewerAuthority,
    target: CommentCreateTarget,
    command_id: u128,
}

/// Ambiguity leaves the original command uncertain. Confirming a posted
/// comment requires the app's separate request with its original draft data.
#[derive(Debug, Eq, PartialEq)]
pub enum CommentCreateOutcome {
    Confirmed(Box<ViewerComment>),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

/// The original draft, start time, and visible comments recorded by the app.
pub struct CommentConfirmation {
    pub body: String,
    pub started: SystemTime,
    pub known_ids: HashSet<String>,
}

/// An explicit recent-comment lookup and the earlier reads it invalidated.
pub struct CommentConfirmationAdmission {
    pub read: Result<CommentConfirmationRead, CommentCreateFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct CommentConfirmationRead {
    viewer: ViewerAuthority,
    target: CommentCreateTarget,
    confirmation: CommentConfirmation,
    subscription: Subscription,
}

impl ViewerWrites {
    /// Validates the issued target and submits once using the live viewer.
    /// The caller retains the original draft and can explicitly confirm it
    /// after an uncertain result. Admission itself makes no read request.
    pub fn submit_new_comment(
        &mut self,
        command: CommentCreateCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<CommentCreateSubmission, CommentCreateFailure> {
        let viewer = self
            .check_command(command.id, &mut context, reads)
            .map_err(CommentCreateFailure::Admission)?;
        command.target.check(context.viewer)?;
        let post = mutation_request(&command, &viewer, endpoints);
        self.commands.insert(command.id);
        let submission = CommentCreateSubmission {
            viewer,
            target: command.target,
            command_id: command.id,
        };
        send(post);
        Ok(submission)
    }

    /// Reads the latest 50 comments for the original issued thread or the
    /// loaded pull request. The app can call this without another submission.
    pub fn begin_comment_confirmation(
        &self,
        thread: Option<ViewerThreadReference>,
        confirmation: CommentConfirmation,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> CommentConfirmationAdmission {
        let mut invalidated = Vec::new();
        let read = (|| {
            if self.generation != context.dashboard.generation {
                return Err(CommentCreateFailure::Admission(
                    ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired),
                ));
            }
            let viewer = ViewerAuthority::capture(&mut context, reads)
                .map_err(CommentCreateFailure::Admission)?;
            let target = match thread {
                Some(thread) => CommentCreateTarget::Thread(thread),
                None => CommentCreateTarget::PullRequest(
                    context
                        .viewer
                        .loaded_pull_request_node()
                        .ok_or(CommentCreateFailure::TargetChanged)?
                        .into(),
                ),
            };
            target.check(context.viewer)?;
            let request = target.recent_request(&viewer, endpoints);
            invalidated = reads.invalidate_authenticated(viewer.scope, |candidate| {
                candidate.origin == request.origin
                    && candidate.target == request.target
                    && target.matches_recent(candidate, &viewer)
            });
            let subscription = reads
                .subscribe(viewer.scope, request)
                .map_err(|error| CommentCreateFailure::Read(ViewerReadError::Read(error)))?;
            Ok(CommentConfirmationRead {
                viewer,
                target,
                confirmation,
                subscription,
            })
        })();
        CommentConfirmationAdmission { read, invalidated }
    }
}

impl CommentCreateTarget {
    fn record(&self, viewer: &mut ViewerReads, comment: &ViewerComment) {
        let thread = match self {
            Self::PullRequest(_) => None,
            Self::Thread(thread) => Some(thread),
        };
        viewer.record_conversation_comment(&comment.id, thread);
    }

    fn check(&self, viewer: &ViewerReads) -> Result<(), CommentCreateFailure> {
        let matches = match self {
            Self::PullRequest(id) => viewer.loaded_pull_request_node() == Some(id.as_str()),
            Self::Thread(reference) => {
                viewer.conversation_thread(reference.id()).as_ref() == Some(reference)
            }
        };
        matches
            .then_some(())
            .ok_or(CommentCreateFailure::TargetChanged)
    }

    fn recent_request(&self, viewer: &ViewerAuthority, endpoints: &ViewerEndpoints) -> ReadRequest {
        match self {
            Self::PullRequest(_) => {
                let fields = ViewerCommentKind::Issue.fields();
                endpoints.graphql(
                    &viewer.address,
                    None,
                    RECENT_COMMENTS,
                    &format!("comments(last: {RECENT_LIMIT}) {{ nodes {{ {fields} }} }}"),
                )
            }
            Self::Thread(thread) => {
                let fields = ViewerCommentKind::Review.fields();
                let query = format!(
                    "query PRRecentReplies($id: ID!) {{\n  node(id: $id) {{ ... on PullRequestReviewThread {{\n    comments(last: {RECENT_LIMIT}) {{ nodes {{ {fields} }} }}\n  }} }}\n}}"
                );
                endpoints.graphql_with_cursor(RECENT_REPLIES, &query, None, |body| {
                    body.push_str("\"id\":");
                    append_json_string(body, thread.id());
                })
            }
        }
    }

    fn matches_recent(&self, request: &ReadRequest, viewer: &ViewerAuthority) -> bool {
        match self {
            Self::PullRequest(_) => {
                matches_graphql_variables(request, RECENT_COMMENTS, |variables| {
                    matches_pull_request(variables, &viewer.address)
                })
            }
            Self::Thread(thread) => {
                matches_graphql_variables(request, RECENT_REPLIES, |variables| {
                    variables.get("id").and_then(Value::as_str) == Some(thread.id())
                })
            }
        }
    }

    fn mutation_comment<'a>(&self, envelope: &'a Value) -> Option<&'a Value> {
        let data = envelope.get("data")?;
        match self {
            Self::PullRequest(_) => data.get("addComment")?.get("commentEdge")?.get("node"),
            Self::Thread(_) => data.get("addPullRequestReviewThreadReply")?.get("comment"),
        }
    }

    fn decode_recent(
        &self,
        bytes: &[u8],
        fields: &impl DetailFields,
    ) -> Result<Vec<ViewerComment>, ViewerReadError> {
        match self {
            Self::PullRequest(_) => pull_request(bytes, |pr| decode_recent_comments(pr, fields)),
            Self::Thread(_) => graphql_data(bytes, |data| {
                let thread = data
                    .get("node")
                    .filter(|node| node.as_object().is_some())
                    .ok_or(ViewerReadError::MissingPullRequest)?;
                decode_recent_comments(thread, fields)
            }),
        }
    }
}

impl CommentCreateSubmission {
    /// Consumes the write result once, preserving uncertainty after lease or
    /// target retirement, a lost reply, or a malformed comment payload.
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
        if self.viewer.check(&mut context, reads).is_err()
            || self.target.check(context.viewer).is_err()
        {
            return uncertain;
        }
        match mutation_envelope(response) {
            Ok(envelope) => self
                .target
                .mutation_comment(&envelope)
                .and_then(|comment| decode_comment(comment, fields).ok())
                .map_or(uncertain, |comment| {
                    self.target.record(context.viewer, &comment);
                    CommentCreateOutcome::Confirmed(Box::new(comment))
                }),
            Err(MutationFailure::Rejected(error)) => CommentCreateOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => uncertain,
        }
    }
}

impl CommentConfirmationRead {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Returns a comment only if there is exactly one qualifying match.
    /// `normalize` supplies the host's Unicode NFC mapping for Swift ID equality.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> Result<Option<ViewerComment>, CommentCreateFailure> {
        self.viewer
            .check(&mut context, reads)
            .map_err(CommentCreateFailure::Admission)?;
        self.target.check(context.viewer)?;
        if completion.scope != self.viewer.scope || completion.subscription != self.subscription {
            return Err(CommentCreateFailure::UnexpectedCompletion);
        }
        let bytes = completion
            .result
            .map_err(|error| CommentCreateFailure::Read(ViewerReadError::Read(error)))?;
        let comments = self
            .target
            .decode_recent(&bytes, fields)
            .map_err(CommentCreateFailure::Read)?;
        let comment = self.confirmation.find_match(comments, normalize);
        if let Some(comment) = &comment {
            self.target.record(context.viewer, comment);
        }
        Ok(comment)
    }
}

impl CommentConfirmation {
    pub(super) fn find_match(
        &self,
        comments: Vec<ViewerComment>,
        normalize: &impl Fn(&str) -> String,
    ) -> Option<ViewerComment> {
        let known_ids: HashSet<_> = self.known_ids.iter().map(|id| normalize(id)).collect();
        let mut matches = comments.into_iter().filter(|comment| {
            comment.viewer_did_author == Some(true)
                && comment.body == self.body
                && !self
                    .started
                    .duration_since(comment.created_at)
                    .is_ok_and(|age| age > Duration::from_secs(1))
                && !known_ids.contains(&normalize(&comment.id))
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }
}

fn decode_recent_comments(
    parent: &Value,
    fields: &impl DetailFields,
) -> Result<Vec<ViewerComment>, ViewerReadError> {
    let comments = parent
        .get("comments")
        .ok_or(ViewerReadError::InvalidField("comments"))?;
    let nodes = comments
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or(ViewerReadError::InvalidField("nodes"))?;
    if nodes.len() > RECENT_LIMIT {
        return Err(ViewerReadError::InvalidField("nodes"));
    }
    // Swift decodes this as [PRComment], so a null entry is a failed read.
    nodes
        .iter()
        .map(|node| decode_comment(node, fields))
        .collect()
}

fn mutation_request(
    command: &CommentCreateCommand,
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
) -> ViewerWritePost {
    let (id, operation, query) = match &command.target {
        CommentCreateTarget::PullRequest(id) => {
            let fields = ViewerCommentKind::Issue.fields();
            (
                id.as_str(),
                "addPullRequestComment",
                format!(
                    "mutation PRComment($id: ID!, $body: String!) {{\n  addComment(input: {{subjectId: $id, body: $body}}) {{\n    commentEdge {{ node {{ {fields} }} }}\n  }}\n}}"
                ),
            )
        }
        CommentCreateTarget::Thread(thread) => {
            let fields = ViewerCommentKind::Review.fields();
            (
                thread.id(),
                "replyToReviewThread",
                format!(
                    "mutation PRReply($id: ID!, $body: String!) {{\n  addPullRequestReviewThreadReply(input: {{pullRequestReviewThreadId: $id, body: $body}}) {{\n    comment {{ {fields} }}\n  }}\n}}"
                ),
            )
        }
    };
    let mut body = graphql_body(&query);
    body.push_str("\"body\":");
    append_json_string(&mut body, &command.body);
    body.push_str(",\"id\":");
    append_json_string(&mut body, id);
    body.push_str("}}");
    ViewerWritePost {
        command_id: command.id,
        scope: viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
