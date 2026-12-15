use super::{
    MutationFailure, ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, mutation_envelope,
};
use crate::json::{Value, append_json_string};
use crate::reads::{
    Clock, Completion, ReadCoordinator, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{
    ViewerConversationSubject, ViewerEndpoints, ViewerReaction, ViewerReactionContent,
    ViewerReadError, ViewerReads, ViewerThreadReference, decode_reactions, graphql_data,
    matches_graphql_variables,
};

const DELETE_PREFLIGHT: &str = "pullRequestCommentDeletePermission";
const DELETE_QUERY: &str = "query PRDeleteCommentPermission($id: ID!) {
  node(id: $id) {
    id __typename
    ... on IssueComment { viewerDidAuthor viewerCanDelete }
    ... on PullRequestReviewComment { viewerDidAuthor viewerCanDelete }
  }
}";

/// Direct updates to the viewer's issued thread or reaction subject.
pub enum ConversationAction {
    Resolution {
        thread: ViewerThreadReference,
        resolved: bool,
    },
    Reaction {
        subject_id: String,
        content: ViewerReactionContent,
        added: bool,
    },
}

pub struct ConversationCommand {
    pub id: u128,
    pub action: ConversationAction,
}

/// Delete an issued issue or review comment. Supply a fresh client mutation
/// UUID in addition to the immutable command ID.
pub struct DeleteCommentCommand {
    pub id: u128,
    pub comment_id: String,
    pub mutation_id: u128,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ConversationFailure {
    Admission(ViewerWriteAdmissionError),
    TargetChanged,
    DeleteUnavailable,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

pub struct DeleteCommentAdmission {
    pub preflight: Result<DeleteCommentPreflight, ConversationFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct DeleteCommentPreflight {
    viewer: ViewerAuthority,
    target: DeleteTarget,
    subscription: Subscription,
    post: ViewerWritePost,
}

pub struct ConversationSubmission {
    viewer: ViewerAuthority,
    confirmed_by: Confirmation,
    command_id: u128,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ThreadResolutionUpdate {
    pub id: String,
    pub is_resolved: bool,
    pub viewer_can_resolve: bool,
    pub viewer_can_unresolve: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ReactionUpdate {
    pub id: String,
    pub viewer_can_react: bool,
    pub reaction_groups: Vec<ViewerReaction>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ConversationUpdate {
    Deleted,
    Resolution(ThreadResolutionUpdate),
    Reaction(ReactionUpdate),
}

/// An ambiguous reply retains the command ID without automatic readback.
#[derive(Debug, Eq, PartialEq)]
pub enum ConversationOutcome {
    Confirmed(ConversationUpdate),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Subject {
    id: String,
    kind: ViewerConversationSubject,
}

impl Subject {
    fn issued(id: String, viewer: &ViewerReads) -> Result<Self, ConversationFailure> {
        let kind = viewer
            .conversation_subject(&id)
            .ok_or(ConversationFailure::TargetChanged)?;
        Ok(Self { id, kind })
    }

    fn is_current(&self, viewer: &ViewerReads) -> bool {
        viewer.conversation_subject(&self.id).as_ref() == Some(&self.kind)
    }
}

struct DeleteTarget {
    subject: Subject,
    kind: DeleteKind,
    token: String,
}

enum DeleteKind {
    Issue,
    Review,
}

impl DeleteKind {
    fn typename(&self) -> &'static str {
        match self {
            Self::Issue => "IssueComment",
            Self::Review => "PullRequestReviewComment",
        }
    }

    fn mutation(&self) -> &'static str {
        match self {
            Self::Issue => "deleteIssueComment",
            Self::Review => "deletePullRequestReviewComment",
        }
    }
}

enum Confirmation {
    Delete(DeleteTarget),
    Resolution(ViewerThreadReference),
    Reaction(Subject),
}

impl ViewerWrites {
    /// Validates the current viewer's issued target and submits a single POST.
    pub fn submit_conversation_action(
        &mut self,
        command: ConversationCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<ConversationSubmission, ConversationFailure> {
        let viewer = self
            .check_command(command.id, &mut context, reads)
            .map_err(ConversationFailure::Admission)?;
        let (confirmed_by, operation, body) = match command.action {
            ConversationAction::Resolution { thread, resolved } => {
                if !current_thread(context.viewer, &thread) {
                    return Err(ConversationFailure::TargetChanged);
                }
                let body = resolution_request(thread.id(), resolved);
                (
                    Confirmation::Resolution(thread),
                    "setReviewThreadResolved",
                    body,
                )
            }
            ConversationAction::Reaction {
                subject_id,
                content,
                added,
            } => {
                let subject = Subject::issued(subject_id, context.viewer)?;
                let body = reaction_request(&subject.id, content, added);
                (
                    Confirmation::Reaction(subject),
                    "setPullRequestReaction",
                    body,
                )
            }
        };
        let post = post(command.id, &viewer, endpoints, operation, body);
        self.commands.insert(command.id);
        let submission = ConversationSubmission {
            viewer,
            confirmed_by,
            command_id: command.id,
        };
        send(post);
        Ok(submission)
    }

    /// Reserves a delete ID and refreshes the exact issued comment's authority.
    /// Send invalidated completions to their original subscribers.
    pub fn begin_delete_comment(
        &mut self,
        command: DeleteCommentCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> DeleteCommentAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(ConversationFailure::Admission)?;
            let subject = Subject::issued(command.comment_id, context.viewer)?;
            let kind = match &subject.kind {
                ViewerConversationSubject::IssueComment => DeleteKind::Issue,
                ViewerConversationSubject::ReviewComment(_) => DeleteKind::Review,
                _ => return Err(ConversationFailure::DeleteUnavailable),
            };
            let token = mutation_uuid(command.mutation_id);
            let target = DeleteTarget {
                subject,
                kind,
                token,
            };
            self.commands.insert(command.id);
            let request =
                endpoints.graphql_with_cursor(DELETE_PREFLIGHT, DELETE_QUERY, None, |body| {
                    body.push_str("\"id\":");
                    append_json_string(body, &target.subject.id);
                });
            invalidated = reads.invalidate_authenticated(viewer.scope, |candidate| {
                candidate.origin == request.origin
                    && candidate.target == request.target
                    && matches_graphql_variables(candidate, DELETE_PREFLIGHT, |variables| {
                        variables.get("id").and_then(Value::as_str)
                            == Some(target.subject.id.as_str())
                    })
            });
            let subscription = reads
                .subscribe(viewer.scope, request)
                .map_err(|error| ConversationFailure::Read(ViewerReadError::Read(error)))?;
            let post = post(
                command.id,
                &viewer,
                endpoints,
                "deletePullRequestComment",
                delete_request(&target),
            );
            Ok(DeleteCommentPreflight {
                viewer,
                target,
                subscription,
                post,
            })
        })();
        DeleteCommentAdmission {
            preflight,
            invalidated,
        }
    }
}

impl DeleteCommentPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Requires the fresh same-node author and delete flags before one POST.
    /// Supply the host's Unicode NFC mapping for Swift node ID equality.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        normalize: &impl Fn(&str) -> String,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<ConversationSubmission, ConversationFailure> {
        self.viewer
            .check(&mut context, reads)
            .map_err(ConversationFailure::Admission)?;
        if !self.target.subject.is_current(context.viewer) {
            return Err(ConversationFailure::TargetChanged);
        }
        if completion.scope != self.viewer.scope || completion.subscription != self.subscription {
            return Err(ConversationFailure::UnexpectedCompletion);
        }
        let bytes = completion
            .result
            .map_err(|error| ConversationFailure::Read(ViewerReadError::Read(error)))?;
        if !self
            .target
            .permitted(&bytes, normalize)
            .map_err(ConversationFailure::Read)?
        {
            return Err(ConversationFailure::DeleteUnavailable);
        }
        let submission = ConversationSubmission {
            viewer: self.viewer,
            confirmed_by: Confirmation::Delete(self.target),
            command_id: self.post.command_id,
        };
        send(self.post);
        Ok(submission)
    }
}

impl DeleteTarget {
    fn permitted(
        &self,
        bytes: &[u8],
        normalize: &impl Fn(&str) -> String,
    ) -> Result<bool, ViewerReadError> {
        graphql_data(bytes, |data| {
            let Some(node) = data.get("node").filter(|node| !node.is_null()) else {
                return Ok(false);
            };
            let id = node
                .get("id")
                .and_then(Value::as_str)
                .ok_or(ViewerReadError::InvalidField("id"))?;
            let typename = node
                .get("__typename")
                .and_then(Value::as_str)
                .ok_or(ViewerReadError::InvalidField("__typename"))?;
            let authored = permission(node, "viewerDidAuthor")?;
            let can_delete = permission(node, "viewerCanDelete")?;
            Ok(normalize(id) == normalize(&self.subject.id)
                && typename == self.kind.typename()
                && authored
                && can_delete)
        })
    }
}

impl ConversationSubmission {
    /// Consumes the single response on the original viewer and target.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        normalize: &impl Fn(&str) -> String,
    ) -> ConversationOutcome {
        let uncertain = ConversationOutcome::Uncertain {
            command_id: self.command_id,
        };
        if self.viewer.check(&mut context, reads).is_err()
            || !self.confirmed_by.is_current(context.viewer)
        {
            return uncertain;
        }
        match mutation_envelope(response) {
            Ok(envelope) => match self.confirmed_by.decode(&envelope, normalize) {
                Some(update) => {
                    if let Confirmation::Delete(target) = self.confirmed_by {
                        context
                            .viewer
                            .remove_conversation_comment(&target.subject.id);
                    }
                    ConversationOutcome::Confirmed(update)
                }
                None => uncertain,
            },
            Err(MutationFailure::Rejected(error)) => ConversationOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => uncertain,
        }
    }
}

impl Confirmation {
    fn is_current(&self, viewer: &ViewerReads) -> bool {
        match self {
            Self::Delete(target) => target.subject.is_current(viewer),
            Self::Resolution(thread) => current_thread(viewer, thread),
            Self::Reaction(target) => target.is_current(viewer),
        }
    }

    fn decode(
        &self,
        envelope: &Value,
        normalize: &impl Fn(&str) -> String,
    ) -> Option<ConversationUpdate> {
        let action = envelope.get("data")?.get("action")?;
        match self {
            Self::Delete(target) => (action.get("clientMutationId")?.as_str()? == target.token)
                .then_some(ConversationUpdate::Deleted),
            Self::Resolution(thread) => {
                let value = action.get("thread")?;
                let id = matching_id(value, thread.id(), normalize)?;
                Some(ConversationUpdate::Resolution(ThreadResolutionUpdate {
                    id: id.into(),
                    is_resolved: value.get("isResolved")?.as_bool()?,
                    viewer_can_resolve: value.get("viewerCanResolve")?.as_bool()?,
                    viewer_can_unresolve: value.get("viewerCanUnresolve")?.as_bool()?,
                }))
            }
            Self::Reaction(subject) => {
                let value = action.get("subject")?;
                let id = matching_id(value, &subject.id, normalize)?;
                Some(ConversationUpdate::Reaction(ReactionUpdate {
                    id: id.into(),
                    viewer_can_react: value.get("viewerCanReact")?.as_bool()?,
                    reaction_groups: decode_reactions(value).ok().flatten()?,
                }))
            }
        }
    }
}

fn current_thread(viewer: &ViewerReads, thread: &ViewerThreadReference) -> bool {
    viewer.conversation_thread(thread.id()).as_ref() == Some(thread)
}

fn matching_id<'a>(
    value: &'a Value,
    expected: &str,
    normalize: &impl Fn(&str) -> String,
) -> Option<&'a str> {
    let id = value.get("id")?.as_str()?;
    (normalize(id) == normalize(expected)).then_some(id)
}

fn permission(node: &Value, name: &'static str) -> Result<bool, ViewerReadError> {
    match node.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(value) => value.as_bool().ok_or(ViewerReadError::InvalidField(name)),
    }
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

fn delete_request(target: &DeleteTarget) -> String {
    let mutation = target.kind.mutation();
    let query = format!(
        "mutation PRDeleteComment($id: ID!, $token: String!) {{\n  action: {mutation}(input: {{id: $id, clientMutationId: $token}}) {{ clientMutationId }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"id\":");
    append_json_string(&mut body, &target.subject.id);
    body.push_str(",\"token\":");
    append_json_string(&mut body, &target.token);
    body.push_str("}}");
    body
}

fn resolution_request(id: &str, resolved: bool) -> String {
    let mutation = if resolved {
        "resolveReviewThread"
    } else {
        "unresolveReviewThread"
    };
    let query = format!(
        "mutation PRResolve($id: ID!) {{\n  action: {mutation}(input: {{threadId: $id}}) {{\n    thread {{ id isResolved viewerCanResolve viewerCanUnresolve }}\n  }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"id\":");
    append_json_string(&mut body, id);
    body.push_str("}}");
    body
}

fn reaction_request(id: &str, content: ViewerReactionContent, added: bool) -> String {
    let mutation = if added {
        "addReaction"
    } else {
        "removeReaction"
    };
    let query = format!(
        "mutation PRReaction($id: ID!, $content: ReactionContent!) {{\n  action: {mutation}(input: {{subjectId: $id, content: $content}}) {{\n    subject {{ id viewerCanReact reactionGroups {{ content viewerHasReacted reactors {{ totalCount }} }} }}\n  }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"content\":");
    append_json_string(&mut body, content.github_name());
    body.push_str(",\"id\":");
    append_json_string(&mut body, id);
    body.push_str("}}");
    body
}

fn post(
    command_id: u128,
    viewer: &ViewerAuthority,
    endpoints: &ViewerEndpoints,
    operation: &'static str,
    body: String,
) -> ViewerWritePost {
    ViewerWritePost {
        command_id,
        scope: viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
