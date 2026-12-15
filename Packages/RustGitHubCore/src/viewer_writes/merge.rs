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
    SUMMARY_FIELDS, ViewerEndpoints, ViewerFreshRead, ViewerMergeMethod, ViewerReadError,
    ViewerSummary, auto_merge_method, decode_summary, matches_graphql_variables,
    matches_pull_request, pull_request,
};

const PREFLIGHT: &str = "pullRequestWritePreflight";

/// An immediate merge or a change to the pull request's auto-merge settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeAction {
    Merge,
    EnableAutoMerge,
    DisableAutoMerge,
}

impl MergeAction {
    fn mutation(self) -> (&'static str, &'static str) {
        match self {
            Self::Merge => ("mergePullRequest", "MergePullRequestInput"),
            Self::EnableAutoMerge => (
                "enablePullRequestAutoMerge",
                "EnablePullRequestAutoMergeInput",
            ),
            Self::DisableAutoMerge => (
                "disablePullRequestAutoMerge",
                "DisablePullRequestAutoMergeInput",
            ),
        }
    }
}

/// A merge command carrying its original ID, the reviewed head and base
/// branch, the selected method and whether the viewer requested a rules bypass.
pub struct MergeCommand {
    pub id: u128,
    pub action: MergeAction,
    pub method: ViewerMergeMethod,
    pub expected_head_oid: String,
    pub expected_base_ref_name: String,
    pub bypass_rules: bool,
}

impl MergeCommand {
    fn confirms(&self, state: &str, auto_merge: Option<ViewerMergeMethod>) -> bool {
        match self.action {
            MergeAction::Merge => state == "MERGED",
            MergeAction::EnableAutoMerge => {
                state == "MERGED" || (state == "OPEN" && auto_merge == Some(self.method))
            }
            MergeAction::DisableAutoMerge => state == "OPEN" && auto_merge.is_none(),
        }
    }

    fn reviewed_node<'a>(&self, summary: &'a ViewerSummary) -> Option<&'a str> {
        if self.expected_head_oid.is_empty()
            || summary.head_ref_oid.as_deref() != Some(self.expected_head_oid.as_str())
            || summary.base_ref_name != self.expected_base_ref_name
        {
            return None;
        }
        summary.id.as_deref().filter(|id| !id.is_empty())
    }

    fn permitted(&self, summary: &ViewerSummary) -> bool {
        if self.action == MergeAction::DisableAutoMerge {
            return !self.bypass_rules
                && summary.state == "OPEN"
                && summary.viewer_can_disable_auto_merge == Some(true)
                && summary.auto_merge_method == Some(self.method);
        }
        let Some(repository) = &summary.repository else {
            return false;
        };
        let method_allowed = match self.method {
            ViewerMergeMethod::Merge => repository.merge_commit_allowed,
            ViewerMergeMethod::Squash => repository.squash_merge_allowed,
            ViewerMergeMethod::Rebase => repository.rebase_merge_allowed,
        };
        if summary.state != "OPEN"
            || summary.is_draft
            || summary.mergeable != "MERGEABLE"
            || summary.is_merge_queue_enabled != Some(false)
            || !repository.can_write()
            || !method_allowed
        {
            return false;
        }
        if self.action == MergeAction::EnableAutoMerge {
            return !self.bypass_rules
                && summary.viewer_can_enable_auto_merge == Some(true)
                && repository.auto_merge_allowed
                && summary.auto_merge_method.is_none();
        }
        if self.bypass_rules && summary.viewer_can_merge_as_admin != Some(true) {
            return false;
        }
        match summary.merge_state_status.as_deref() {
            Some("CLEAN" | "HAS_HOOKS" | "UNSTABLE") => true,
            Some("BLOCKED" | "BEHIND") => self.bypass_rules,
            _ => false,
        }
    }
}

/// A merge command rejected before submitting any mutation.
#[derive(Debug, Eq, PartialEq)]
pub enum MergeFailure {
    Admission(ViewerWriteAdmissionError),
    ReviewedRevisionChanged,
    Unavailable,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The fresh summary preflight and targeted cancellation results. Deliver
/// cancellations to their original callers even when the new read cannot start.
pub struct MergeAdmission {
    pub preflight: Result<MergePreflight, MergeFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct MergePreflight {
    target: Target,
    subscription: Subscription,
}

/// GitHub already reports the requested state, or the transport received one POST.
pub enum MergeDispatch {
    AlreadyApplied(MergeUpdate),
    Submitted(MergeSubmission),
}

pub struct MergeSubmission {
    target: Target,
    node_id: String,
}

/// A mutation terminal or one fresh full-summary read after ambiguity. Deliver
/// the invalidated subscribers even when readback admission fails.
pub struct MergeMutation {
    pub next: MergeNext,
    pub invalidated: Vec<Completion>,
}

pub enum MergeNext {
    Finished(MergeOutcome),
    Readback(MergeReadback),
}

pub struct MergeReadback {
    target: Target,
    subscription: Subscription,
    node_id: String,
}

/// The confirmed state and auto-merge method returned by GitHub.
#[derive(Debug, Eq, PartialEq)]
pub struct MergeUpdate {
    pub id: String,
    pub state: String,
    pub auto_merge_method: Option<ViewerMergeMethod>,
}

/// A confirmed update, a definite denial, or the original uncertain command.
#[derive(Debug, Eq, PartialEq)]
pub enum MergeOutcome {
    Confirmed(MergeUpdate),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Target {
    viewer: ViewerAuthority,
    command: MergeCommand,
    origin: Origin,
    graphql_target: String,
}

impl Target {
    fn subscribe(
        &self,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        let address = &self.viewer.address;
        let scope = self.viewer.scope;
        let invalidated = reads.invalidate_authenticated(scope, |request| {
            request.origin == self.origin
                && request.target == self.graphql_target
                && matches_graphql_variables(request, PREFLIGHT, |variables| {
                    matches_pull_request(variables, address)
                })
        });
        let request = endpoints.graphql(address, None, PREFLIGHT, SUMMARY_FIELDS);
        let subscription = reads
            .subscribe(scope, request)
            .map_err(ViewerReadError::Read);
        ViewerFreshRead {
            subscription,
            invalidated,
        }
    }

    fn complete_summary(
        &self,
        subscription: Subscription,
        completion: Completion,
        fields: &impl DetailFields,
    ) -> Result<ViewerSummary, MergeFailure> {
        if completion.scope != self.viewer.scope || completion.subscription != subscription {
            return Err(MergeFailure::UnexpectedCompletion);
        }
        let bytes = completion
            .result
            .map_err(|error| MergeFailure::Read(ViewerReadError::Read(error)))?;
        pull_request(&bytes, |pr| decode_summary(pr, fields)).map_err(MergeFailure::Read)
    }

    fn uncertain(&self) -> MergeOutcome {
        MergeOutcome::Uncertain {
            command_id: self.command.id,
        }
    }
}

impl ViewerWrites {
    /// Reserves the original command and privately fetches the complete Swift
    /// write preflight for the viewer's original authenticated PR.
    pub fn begin_merge(
        &mut self,
        command: MergeCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> MergeAdmission {
        let viewer = match self.check_command(command.id, &mut context, reads) {
            Ok(viewer) => viewer,
            Err(error) => {
                return MergeAdmission {
                    preflight: Err(MergeFailure::Admission(error)),
                    invalidated: Vec::new(),
                };
            }
        };
        self.commands.insert(command.id);
        let target = Target {
            viewer,
            command,
            origin: endpoints.graphql_origin.clone(),
            graphql_target: endpoints.graphql_target.clone(),
        };
        let fresh = target.subscribe(endpoints, reads);
        let preflight = fresh
            .subscription
            .map(|subscription| MergePreflight {
                target,
                subscription,
            })
            .map_err(MergeFailure::Read);
        MergeAdmission {
            preflight,
            invalidated: fresh.invalidated,
        }
    }
}

impl MergePreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Checks the reviewed head and base, then the already-applied result and
    /// the action-specific fresh permissions before handing one POST to transport.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<MergeDispatch, MergeFailure> {
        self.target
            .viewer
            .check(&mut context, reads)
            .map_err(MergeFailure::Admission)?;
        let summary = self
            .target
            .complete_summary(self.subscription, completion, fields)?;
        let command = &self.target.command;
        let node_id = command
            .reviewed_node(&summary)
            .ok_or(MergeFailure::ReviewedRevisionChanged)?
            .to_owned();
        if command.confirms(&summary.state, summary.auto_merge_method) {
            return Ok(MergeDispatch::AlreadyApplied(update_summary(
                summary, node_id,
            )));
        }
        if !command.permitted(&summary) {
            return Err(MergeFailure::Unavailable);
        }
        send(mutation_request(&self.target, &node_id));
        Ok(MergeDispatch::Submitted(MergeSubmission {
            target: self.target,
            node_id,
        }))
    }
}

impl MergeSubmission {
    /// Accepts the original mutation reply when it confirms the selected
    /// action, or requests one fresh scoped summary on an ambiguous reply.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> MergeMutation {
        let uncertain = self.target.uncertain();
        if self.target.viewer.check(&mut context, reads).is_err()
            || self.target.origin != endpoints.graphql_origin
            || self.target.graphql_target != endpoints.graphql_target
        {
            return MergeMutation::finished(uncertain);
        }
        match mutation_envelope(response) {
            Ok(envelope) => {
                if let Some(update) = decode_update(&envelope)
                    && update.id == self.node_id
                    && self
                        .target
                        .command
                        .confirms(&update.state, update.auto_merge_method)
                {
                    return MergeMutation::finished(MergeOutcome::Confirmed(update));
                }
            }
            Err(MutationFailure::Rejected(error)) => {
                return MergeMutation::finished(MergeOutcome::Rejected(error));
            }
            Err(MutationFailure::Uncertain) => {}
        }
        let fresh = self.target.subscribe(endpoints, reads);
        let next = match fresh.subscription {
            Ok(subscription) => MergeNext::Readback(MergeReadback {
                target: self.target,
                node_id: self.node_id,
                subscription,
            }),
            Err(_) => MergeNext::Finished(uncertain),
        };
        MergeMutation {
            next,
            invalidated: fresh.invalidated,
        }
    }
}

impl MergeMutation {
    fn finished(outcome: MergeOutcome) -> Self {
        Self {
            next: MergeNext::Finished(outcome),
            invalidated: Vec::new(),
        }
    }
}

impl MergeReadback {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Accepts only the original subscriber, reviewed head and branch, exact
    /// node and the action's confirmed state. Any other result stays uncertain.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> MergeOutcome {
        if self.target.viewer.check(&mut context, reads).is_ok()
            && let Ok(summary) = self
                .target
                .complete_summary(self.subscription, completion, fields)
            && self.target.command.reviewed_node(&summary) == Some(self.node_id.as_str())
            && self
                .target
                .command
                .confirms(&summary.state, summary.auto_merge_method)
        {
            return MergeOutcome::Confirmed(update_summary(summary, self.node_id));
        }
        self.target.uncertain()
    }
}

fn update_summary(summary: ViewerSummary, id: String) -> MergeUpdate {
    MergeUpdate {
        id,
        state: summary.state,
        auto_merge_method: summary.auto_merge_method,
    }
}

fn decode_update(envelope: &Value) -> Option<MergeUpdate> {
    let node = envelope.get("data")?.get("action")?.get("pullRequest")?;
    node.get("autoMergeRequest")?;
    Some(MergeUpdate {
        id: node.get("id")?.as_str()?.into(),
        state: node.get("state")?.as_str()?.into(),
        auto_merge_method: auto_merge_method(node).ok()?,
    })
}

fn mutation_request(target: &Target, node_id: &str) -> ViewerWritePost {
    let command = &target.command;
    let (operation, input) = command.action.mutation();
    let query = format!(
        "mutation PRMerge($input: {input}!) {{\n  \
         action: {operation}(input: $input) {{ pullRequest {{ id state autoMergeRequest {{ mergeMethod }} }} }}\n}}"
    );
    let mut body = graphql_body(&query);
    body.push_str("\"input\":{");
    if command.action != MergeAction::DisableAutoMerge {
        body.push_str("\"expectedHeadOid\":");
        append_json_string(&mut body, &command.expected_head_oid);
        body.push_str(",\"mergeMethod\":");
        let method = match command.method {
            ViewerMergeMethod::Merge => "MERGE",
            ViewerMergeMethod::Squash => "SQUASH",
            ViewerMergeMethod::Rebase => "REBASE",
        };
        append_json_string(&mut body, method);
        body.push(',');
    }
    body.push_str("\"pullRequestId\":");
    append_json_string(&mut body, node_id);
    body.push_str("}}}");
    ViewerWritePost {
        command_id: command.id,
        scope: target.viewer.scope,
        origin: target.origin.clone(),
        target: target.graphql_target.clone(),
        operation,
        body: body.into_bytes(),
    }
}
