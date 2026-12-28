use super::{
    MutationFailure, ViewerAuthority, ViewerWriteAdmissionError, ViewerWritePost,
    ViewerWriteRejection, ViewerWriteScope, ViewerWrites, graphql_body, mutation_envelope,
};
use crate::dashboard_details::DetailFields;
use crate::json::append_json_string;
use crate::reads::{
    Clock, Completion, Origin, ReadCoordinator, Response, Subscription, Transport, TransportFailure,
};
use crate::viewer::{
    LIFECYCLE_FIELDS, ViewerConversationResult, ViewerEndpoints, ViewerLifecycleState,
    ViewerLifecycleStatus, ViewerReadError, decode_lifecycle,
};

/// A change to the stage, open, archived or locked state of a pull request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleAction {
    ReadyForReview,
    ConvertToDraft,
    Close,
    Reopen,
    Archive,
    Unarchive,
    Lock,
    Unlock,
}

impl LifecycleAction {
    fn is_applied(self, status: &ViewerLifecycleStatus) -> bool {
        use ViewerLifecycleState::{Closed, Open};
        match self {
            Self::ReadyForReview => status.state == Open && !status.is_draft,
            Self::ConvertToDraft => status.state == Open && status.is_draft,
            Self::Close => status.state == Closed,
            Self::Reopen => status.state == Open,
            Self::Archive => status.is_archived == Some(true),
            Self::Unarchive => status.is_archived == Some(false),
            Self::Lock => status.locked == Some(true),
            Self::Unlock => status.locked == Some(false),
        }
    }

    fn permitted(self, status: &ViewerLifecycleStatus) -> bool {
        use ViewerLifecycleState::{Closed, Merged, Open};
        let repository = status.repository.as_ref();
        let can_write = repository.is_some_and(|repository| repository.can_write());
        // GitHub lets the triage role archive, and only writers lock a conversation.
        let can_triage = repository.is_some_and(|repository| repository.can_triage());
        if self == Self::Unarchive {
            return status.is_archived == Some(true) && can_triage;
        }
        status.is_archived == Some(false)
            && match self {
                Self::ReadyForReview | Self::ConvertToDraft => {
                    status.state == Open && (status.viewer_did_author == Some(true) || can_write)
                }
                Self::Close => status.state == Open && status.viewer_can_close == Some(true),
                Self::Reopen => status.state == Closed && status.viewer_can_reopen == Some(true),
                Self::Archive => status.state != Merged && can_triage,
                Self::Lock | Self::Unlock => status.locked.is_some() && can_write,
                Self::Unarchive => false,
            }
    }

    fn mutation(self) -> (&'static str, &'static str) {
        match self {
            Self::ReadyForReview => (
                "markPullRequestReadyForReview",
                "MarkPullRequestReadyForReviewInput",
            ),
            Self::ConvertToDraft => (
                "convertPullRequestToDraft",
                "ConvertPullRequestToDraftInput",
            ),
            Self::Close => ("closePullRequest", "ClosePullRequestInput"),
            Self::Reopen => ("reopenPullRequest", "ReopenPullRequestInput"),
            Self::Archive => ("archivePullRequest", "ArchivePullRequestInput"),
            Self::Unarchive => ("unarchivePullRequest", "UnarchivePullRequestInput"),
            Self::Lock => ("lockLockable", "LockLockableInput"),
            Self::Unlock => ("unlockLockable", "UnlockLockableInput"),
        }
    }

    /// The input's node ID field and the payload selection around the status fields.
    fn shape(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Lock => (
                "lockableId",
                "pullRequest: lockedRecord { ... on PullRequest",
                " }",
            ),
            Self::Unlock => (
                "lockableId",
                "pullRequest: unlockedRecord { ... on PullRequest",
                " }",
            ),
            _ => ("pullRequestId", "pullRequest", ""),
        }
    }
}

/// A lifecycle action carrying the original command ID and displayed status.
/// Only the node, state and draft flag of `expected` participate in comparison.
pub struct LifecycleCommand {
    pub id: u128,
    pub action: LifecycleAction,
    pub expected: ViewerLifecycleStatus,
}

/// A lifecycle command rejected before submitting any mutation.
#[derive(Debug, Eq, PartialEq)]
pub enum LifecycleFailure {
    Admission(ViewerWriteAdmissionError),
    StaleLifecycle,
    UnavailableLifecycle,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The fresh status preflight and targeted cancellation results. Deliver
/// cancellations to their original callers even when admission fails.
pub struct LifecycleAdmission {
    pub preflight: Result<LifecyclePreflight, LifecycleFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct LifecyclePreflight {
    change: Change,
    expected_state: ViewerLifecycleState,
    expected_draft: bool,
    subscription: Subscription,
    post: ViewerWritePost,
}

/// The current status already matches, or the transport received one POST.
pub enum LifecycleDispatch {
    AlreadyApplied(ViewerLifecycleStatus),
    Submitted(LifecycleSubmission),
}

pub struct LifecycleSubmission {
    change: Change,
    origin: Origin,
    target: String,
}

/// The mutation result or one fresh readback after an ambiguous response.
/// Deliver invalidated subscribers even when readback admission fails.
pub struct LifecycleMutation {
    pub next: LifecycleNext,
    pub invalidated: Vec<Completion>,
}

pub enum LifecycleNext {
    Finished(LifecycleOutcome),
    Readback(LifecycleReadback),
}

pub struct LifecycleReadback {
    change: Change,
    subscription: Subscription,
}

/// The typed confirmed status, a definite denial, or an uncertain result
/// correlated with the original command for the app's later status check.
#[derive(Debug, Eq, PartialEq)]
pub enum LifecycleOutcome {
    Confirmed(ViewerLifecycleStatus),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Change {
    viewer: ViewerAuthority,
    command_id: u128,
    node_id: String,
    action: LifecycleAction,
}

impl Change {
    fn confirms(&self, status: &ViewerLifecycleStatus) -> bool {
        status.id == self.node_id && self.action.is_applied(status)
    }

    fn uncertain(&self) -> LifecycleOutcome {
        LifecycleOutcome::Uncertain {
            command_id: self.command_id,
        }
    }
}

impl ViewerWrites {
    /// Reserves the original command ID and reads the current state from the
    /// same pull request address under the original viewer and credential lease.
    pub fn begin_lifecycle(
        &mut self,
        command: LifecycleCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LifecycleAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(LifecycleFailure::Admission)?;
            self.commands.insert(command.id);
            let fresh =
                context
                    .viewer
                    .subscribe_lifecycle_status(context.dashboard, endpoints, reads);
            invalidated = fresh.invalidated;
            let subscription = fresh.subscription.map_err(LifecycleFailure::Read)?;
            let change = Change {
                viewer,
                command_id: command.id,
                node_id: command.expected.id,
                action: command.action,
            };
            let post = mutation_request(endpoints, &change);
            Ok(LifecyclePreflight {
                change,
                expected_state: command.expected.state,
                expected_draft: command.expected.is_draft,
                subscription,
                post,
            })
        })();
        LifecycleAdmission {
            preflight,
            invalidated,
        }
    }
}

impl LifecyclePreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Confirms the same PR node, then checks the applied state, displayed
    /// baseline and fresh permissions in Swift's order before starting the POST.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<LifecycleDispatch, LifecycleFailure> {
        self.change
            .viewer
            .check(&mut context, reads)
            .map_err(LifecycleFailure::Admission)?;
        if completion.subscription != self.subscription
            || completion.scope != self.change.viewer.scope
        {
            return Err(LifecycleFailure::UnexpectedCompletion);
        }
        let current = context
            .viewer
            .complete_conversation(completion, context.dashboard, reads, fields)
            .map_err(LifecycleFailure::Read)?;
        let ViewerConversationResult::LifecycleStatus(status) = current else {
            return Err(LifecycleFailure::UnexpectedCompletion);
        };
        if self.change.node_id.is_empty() || status.id != self.change.node_id {
            return Err(LifecycleFailure::StaleLifecycle);
        }
        let action = self.change.action;
        if action.is_applied(&status) {
            return Ok(LifecycleDispatch::AlreadyApplied(status));
        }
        if status.state != self.expected_state || status.is_draft != self.expected_draft {
            return Err(LifecycleFailure::StaleLifecycle);
        }
        if !action.permitted(&status) {
            return Err(LifecycleFailure::UnavailableLifecycle);
        }
        let submission = LifecycleSubmission {
            change: self.change,
            origin: self.post.origin.clone(),
            target: self.post.target.clone(),
        };
        send(self.post);
        Ok(LifecycleDispatch::Submitted(submission))
    }
}

impl LifecycleSubmission {
    /// Confirms a typed response on the original viewer. An ambiguous reply
    /// admits one fresh lifecycle read on the same endpoint and lease.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> LifecycleMutation {
        let uncertain = self.change.uncertain();
        if self.change.viewer.check(&mut context, reads).is_err()
            || self.origin != endpoints.graphql_origin
            || self.target != endpoints.graphql_target
        {
            return LifecycleMutation::finished(uncertain);
        }
        match mutation_envelope(response) {
            Ok(envelope) => {
                let status = envelope
                    .get("data")
                    .and_then(|data| data.get("action"))
                    .and_then(|action| action.get("pullRequest"))
                    .and_then(|node| decode_lifecycle(node).ok());
                if let Some(status) = status.filter(|status| self.change.confirms(status)) {
                    return LifecycleMutation::finished(LifecycleOutcome::Confirmed(status));
                }
            }
            Err(MutationFailure::Rejected(error)) => {
                return LifecycleMutation::finished(LifecycleOutcome::Rejected(error));
            }
            Err(MutationFailure::Uncertain) => {}
        }
        let readback =
            context
                .viewer
                .subscribe_lifecycle_status(context.dashboard, endpoints, reads);
        let next = match readback.subscription {
            Ok(subscription) => LifecycleNext::Readback(LifecycleReadback {
                change: self.change,
                subscription,
            }),
            Err(_) => LifecycleNext::Finished(uncertain),
        };
        LifecycleMutation {
            next,
            invalidated: readback.invalidated,
        }
    }
}

impl LifecycleMutation {
    fn finished(outcome: LifecycleOutcome) -> Self {
        Self {
            next: LifecycleNext::Finished(outcome),
            invalidated: Vec::new(),
        }
    }
}

impl LifecycleReadback {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Resolves uncertainty only with the requested state on the original
    /// node, from the exact fresh subscriber and its still-current viewer.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> LifecycleOutcome {
        if completion.subscription != self.subscription
            || completion.scope != self.change.viewer.scope
            || self.change.viewer.check(&mut context, reads).is_err()
        {
            return self.change.uncertain();
        }
        match context
            .viewer
            .complete_conversation(completion, context.dashboard, reads, fields)
        {
            Ok(ViewerConversationResult::LifecycleStatus(status))
                if self.change.confirms(&status) =>
            {
                LifecycleOutcome::Confirmed(status)
            }
            _ => self.change.uncertain(),
        }
    }
}

fn mutation_request(endpoints: &ViewerEndpoints, change: &Change) -> ViewerWritePost {
    let (operation, input) = change.action.mutation();
    let (node, payload, close) = change.action.shape();
    let query = format!(
        "mutation PRLifecycle($input: {input}!) {{\n  \
         action: {operation}(input: $input) {{ {payload} {{ {LIFECYCLE_FIELDS} }}{close} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str(&format!("\"input\":{{\"{node}\":"));
    append_json_string(&mut body, &change.node_id);
    body.push_str("}}}");
    ViewerWritePost {
        command_id: change.command_id,
        scope: change.viewer.scope,
        origin: endpoints.graphql_origin.clone(),
        target: endpoints.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
