use super::{
    MutationFailure, ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, mutation_envelope,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::{
    Clock, Completion, Origin, ReadCoordinator, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{
    ViewerComment, ViewerCommentKind, ViewerCommentTarget, ViewerCommentVersion,
    ViewerConversationResult, ViewerEndpoints, ViewerReadError, decode_comment,
};
use std::time::SystemTime;

/// An edit requested on the original viewer, using the canonical displayed version.
pub struct CommentEditCommand<'a> {
    pub id: u128,
    pub target: ViewerCommentTarget,
    pub body: String,
    pub expected: ViewerCommentVersion<'a>,
}

/// A comment edit rejected before a mutation is submitted.
#[derive(Debug, Eq, PartialEq)]
pub enum CommentEditFailure {
    Admission(ViewerWriteAdmissionError),
    EmptyComment,
    UnavailableComment,
    StaleComment,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The fresh comment preflight and targeted cancellation results. Deliver
/// cancellations to their original callers even if preflight admission fails.
pub struct CommentEditAdmission {
    pub preflight: Result<CommentEditPreflight, CommentEditFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct CommentEditPreflight {
    edit: Edit,
    expected_body: String,
    expected_edited_at: Option<SystemTime>,
    subscription: Subscription,
    post: ViewerWritePost,
}

/// The fresh comment already matched, or a single POST was handed to the transport.
pub enum CommentEditDispatch {
    AlreadyApplied(ViewerComment),
    Submitted(CommentEditSubmission),
}

pub struct CommentEditSubmission {
    edit: Edit,
    origin: Origin,
    target: String,
}

/// A mutation terminal or one fresh readback for an ambiguous reply. Deliver
/// invalidated subscribers even when the new read cannot be admitted.
pub struct CommentEditMutation {
    pub next: CommentEditNext,
    pub invalidated: Vec<Completion>,
}

pub enum CommentEditNext {
    Finished(CommentEditOutcome),
    Readback(CommentEditReadback),
}

pub struct CommentEditReadback {
    edit: Edit,
    subscription: Subscription,
}

/// A typed comment confirmation, a definite rejection, or an uncertain edit
/// correlated to its unchanged command ID. The app can check the same target
/// later without resubmitting its draft.
#[derive(Debug, Eq, PartialEq)]
pub enum CommentEditOutcome {
    Confirmed(ViewerComment),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Edit {
    viewer: ViewerAuthority,
    id: u128,
    target: ViewerCommentTarget,
    body: String,
}

impl Edit {
    fn check(
        &self,
        context: &mut ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> Result<(), CommentEditFailure> {
        self.viewer
            .check(context, reads)
            .map_err(CommentEditFailure::Admission)?;
        if !context.viewer.matches_comment_parent(&self.target) {
            return Err(CommentEditFailure::UnavailableComment);
        }
        Ok(())
    }

    fn matches(&self, comment: &ViewerComment) -> bool {
        comment.id == self.target.id
            && comment.pull_request_id.as_deref() == Some(self.target.pull_request_id.as_str())
            && comment.body == self.body
    }

    fn uncertain(&self) -> CommentEditOutcome {
        CommentEditOutcome::Uncertain {
            command_id: self.id,
        }
    }
}

impl ViewerWrites {
    /// Reserves the original command ID and routes the existing fresh comment
    /// lookup to its exact node and parent on this viewer.
    pub fn begin_comment_edit(
        &mut self,
        command: CommentEditCommand<'_>,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> CommentEditAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(CommentEditFailure::Admission)?;
            if command.body.trim().is_empty() {
                return Err(CommentEditFailure::EmptyComment);
            }
            if !context.viewer.matches_comment_parent(&command.target) {
                return Err(CommentEditFailure::UnavailableComment);
            }
            self.commands.insert(command.id);
            let fresh = context.viewer.subscribe_comment(
                &command.target,
                context.dashboard,
                endpoints,
                reads,
            );
            invalidated = fresh.invalidated;
            let subscription = fresh.subscription.map_err(CommentEditFailure::Read)?;
            let edit = Edit {
                viewer,
                id: command.id,
                target: command.target,
                body: command.body,
            };
            let post = mutation_request(endpoints, &edit);
            Ok(CommentEditPreflight {
                edit,
                expected_body: command.expected.body.to_owned(),
                expected_edited_at: command.expected.last_edited_at,
                subscription,
                post,
            })
        })();
        CommentEditAdmission {
            preflight,
            invalidated,
        }
    }
}

impl CommentEditPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Accepts only the original fresh read. Current body equality returns
    /// the already applied edit. A new edit requires live permission and the
    /// exact original Markdown bytes and edit timestamp before the one-shot POST.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<CommentEditDispatch, CommentEditFailure> {
        self.edit.check(&mut context, reads)?;
        if completion.subscription != self.subscription
            || completion.scope != self.edit.viewer.scope
        {
            return Err(CommentEditFailure::UnexpectedCompletion);
        }
        let result = context
            .viewer
            .complete_conversation(completion, context.dashboard, reads, fields)
            .map_err(|error| match error {
                ViewerReadError::Viewer(crate::viewer::ViewerError::UnavailableComment) => {
                    CommentEditFailure::UnavailableComment
                }
                error => CommentEditFailure::Read(error),
            })?;
        let ViewerConversationResult::Comment(current) = result else {
            return Err(CommentEditFailure::UnexpectedCompletion);
        };
        if self.edit.matches(&current) {
            return Ok(CommentEditDispatch::AlreadyApplied(current));
        }
        if current.viewer_can_update != Some(true) {
            return Err(CommentEditFailure::UnavailableComment);
        }
        if current.edit_version()
            != (ViewerCommentVersion {
                body: &self.expected_body,
                last_edited_at: self.expected_edited_at,
            })
        {
            return Err(CommentEditFailure::StaleComment);
        }
        let submission = CommentEditSubmission {
            edit: self.edit,
            origin: self.post.origin.clone(),
            target: self.post.target.clone(),
        };
        send(self.post);
        Ok(CommentEditDispatch::Submitted(submission))
    }
}

impl CommentEditSubmission {
    /// Accepts a matching typed mutation response. After an ambiguous response,
    /// admits one fresh read of the same comment while the original viewer and
    /// lease still own the write. A definite denial does not trigger readback.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> CommentEditMutation {
        let uncertain = self.edit.uncertain();
        if self.edit.check(&mut context, reads).is_err()
            || self.origin != endpoints.graphql_origin
            || self.target != endpoints.graphql_target
        {
            return CommentEditMutation::finished(uncertain);
        }
        match mutation_envelope(response) {
            Ok(envelope) => {
                if let Some(comment) = self.edit.decode_mutation_comment(&envelope, fields) {
                    return CommentEditMutation::finished(CommentEditOutcome::Confirmed(comment));
                }
            }
            Err(MutationFailure::Rejected(error)) => {
                return CommentEditMutation::finished(CommentEditOutcome::Rejected(error));
            }
            Err(MutationFailure::Uncertain) => {}
        }
        let readback = context.viewer.subscribe_comment(
            &self.edit.target,
            context.dashboard,
            endpoints,
            reads,
        );
        let next = match readback.subscription {
            Ok(subscription) => CommentEditNext::Readback(CommentEditReadback {
                edit: self.edit,
                subscription,
            }),
            Err(_) => CommentEditNext::Finished(uncertain),
        };
        CommentEditMutation {
            next,
            invalidated: readback.invalidated,
        }
    }
}

impl CommentEditMutation {
    fn finished(outcome: CommentEditOutcome) -> Self {
        Self {
            next: CommentEditNext::Finished(outcome),
            invalidated: Vec::new(),
        }
    }
}

impl CommentEditReadback {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Consumes the single automatic readback. A missing or newer result that
    /// differs from the submitted bytes leaves the original command uncertain.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> CommentEditOutcome {
        if completion.subscription != self.subscription
            || completion.scope != self.edit.viewer.scope
            || self.edit.check(&mut context, reads).is_err()
        {
            return self.edit.uncertain();
        }
        match context
            .viewer
            .complete_conversation(completion, context.dashboard, reads, fields)
        {
            Ok(ViewerConversationResult::Comment(comment)) if self.edit.matches(&comment) => {
                CommentEditOutcome::Confirmed(comment)
            }
            _ => self.edit.uncertain(),
        }
    }
}

impl Edit {
    fn decode_mutation_comment(
        &self,
        envelope: &Value,
        fields: &impl DetailFields,
    ) -> Option<ViewerComment> {
        let node = envelope.get("data")?.get("action")?.get("comment")?;
        if let Some(kind) = node.get("__typename")
            && !kind.is_null()
            && kind.as_str() != Some(self.target.kind.fragment())
        {
            return None;
        }
        let comment = decode_comment(node, fields).ok()?;
        self.matches(&comment).then_some(comment)
    }
}

fn mutation_request(endpoints: &ViewerEndpoints, edit: &Edit) -> ViewerWritePost {
    let (operation, input, response) = match edit.target.kind {
        ViewerCommentKind::Issue => ("updateIssueComment", "id", "issueComment"),
        ViewerCommentKind::Review => (
            "updatePullRequestReviewComment",
            "pullRequestReviewCommentId",
            "pullRequestReviewComment",
        ),
        ViewerCommentKind::ReviewBody => (
            "updatePullRequestReview",
            "pullRequestReviewId",
            "pullRequestReview",
        ),
    };
    let fields = edit.target.kind.fields();
    let query = format!(
        "mutation PREditComment($id: ID!, $body: String!) {{\n  \
         action: {operation}(input: {{{input}: $id, body: $body}}) {{\n    \
         comment: {response} {{ {fields} pullRequest {{ id }} }}\n  }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"body\":");
    append_json_string(&mut body, &edit.body);
    body.push_str(",\"id\":");
    append_json_string(&mut body, &edit.target.id);
    body.push_str("}}");
    ViewerWritePost {
        command_id: edit.id,
        scope: edit.viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
