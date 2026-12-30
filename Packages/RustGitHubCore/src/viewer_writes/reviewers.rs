use super::summary::SummaryFailure;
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
    ViewerConnection, ViewerEndpoints, ViewerReadError, ViewerReviewRequest,
    decode_review_requests, review_request_fields,
};
use std::collections::HashSet;

const QUERY: &str = concat!(
    "mutation PRRequestReviewers($id: ID!, $users: [ID!]!) {
  requestReviews(input: {pullRequestId: $id, userIds: $users, union: true}) {
    pullRequest { id ",
    review_request_fields!(),
    " }
  }
}"
);

/// Adds individual review requests for the selected user IDs in caller order.
pub struct ReviewersCommand {
    pub id: u128,
    pub user_ids: Vec<String>,
}

/// A pre-dispatch failure. No mutation was submitted.
#[derive(Debug, Eq, PartialEq)]
pub enum ReviewersFailure {
    Admission(ViewerWriteAdmissionError),
    InvalidSelection,
    Unavailable,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The write preflight and cancelled subscriptions to deliver to their callers.
pub struct ReviewersAdmission {
    pub preflight: Result<ReviewersPreflight, ReviewersFailure>,
    pub invalidated: Vec<Completion>,
}

struct SelectedReviewer {
    id: String,
    normalized_id: String,
}

pub struct ReviewersPreflight {
    viewer: ViewerAuthority,
    command_id: u128,
    selected: Vec<SelectedReviewer>,
    origin: Origin,
    graphql_target: String,
    subscription: Subscription,
}

/// GitHub already has every selected reviewer, or one POST was handed off.
pub enum ReviewersDispatch {
    AlreadyApplied(ReviewersUpdate),
    Submitted(ReviewersSubmission),
}

pub struct ReviewersSubmission {
    viewer: ViewerAuthority,
    command_id: u128,
    normalized_node_id: String,
}

/// GitHub's updated review requests on the original pull request node.
#[derive(Debug, Eq, PartialEq)]
pub struct ReviewersUpdate {
    pub id: String,
    pub review_requests: ViewerConnection<ViewerReviewRequest>,
}

/// An uncertain result leaves reviewer selection and revalidation to the app.
#[derive(Debug, Eq, PartialEq)]
pub enum ReviewersOutcome {
    Confirmed(ReviewersUpdate),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

impl ViewerWrites {
    /// Validates the ordered selection and requests the private fresh PR summary.
    /// Supply the same host Unicode NFC mapping through admission, dispatch and
    /// completion to match Swift String equality. The original IDs go on the wire.
    pub fn begin_reviewers(
        &mut self,
        command: ReviewersCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        normalize: &impl Fn(&str) -> String,
    ) -> ReviewersAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(ReviewersFailure::Admission)?;
            let selected: Vec<_> = command
                .user_ids
                .into_iter()
                .map(|id| SelectedReviewer {
                    normalized_id: normalize(&id),
                    id,
                })
                .collect();
            let mut seen = HashSet::with_capacity(selected.len());
            if selected.is_empty()
                || selected
                    .iter()
                    .any(|user| user.id.is_empty() || !seen.insert(user.normalized_id.as_str()))
            {
                return Err(ReviewersFailure::InvalidSelection);
            }
            self.commands.insert(command.id);
            let fresh = viewer.subscribe_write_summary(endpoints, reads);
            invalidated = fresh.invalidated;
            let subscription = fresh.subscription.map_err(ReviewersFailure::Read)?;
            Ok(ReviewersPreflight {
                viewer,
                command_id: command.id,
                selected,
                subscription,
                origin: endpoints.graphql_origin.clone(),
                graphql_target: endpoints.graphql_target.clone(),
            })
        })();
        ReviewersAdmission {
            preflight,
            invalidated,
        }
    }
}

impl ReviewersPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Checks the fresh triage permission before looking at existing requests.
    /// A mutation adds only missing users and preserves existing requests.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<ReviewersDispatch, ReviewersFailure> {
        self.viewer
            .check(&mut context, reads)
            .map_err(ReviewersFailure::Admission)?;
        let current = self
            .viewer
            .complete_write_summary(self.subscription, completion, fields)
            .map_err(|error| match error {
                SummaryFailure::UnexpectedCompletion => ReviewersFailure::UnexpectedCompletion,
                SummaryFailure::Read(error) => ReviewersFailure::Read(error),
            })?;
        // GitHub lets the triage role request reviews without edit access.
        let permitted = current.is_archived != Some(true)
            && current
                .repository
                .is_some_and(|repository| repository.can_triage());
        let Some(id) = current.id.filter(|_| permitted) else {
            return Err(ReviewersFailure::Unavailable);
        };
        let requested: HashSet<_> = current
            .review_requests
            .iter()
            .flat_map(|connection| &connection.nodes)
            .filter_map(|node| node.requested_reviewer.as_ref())
            .map(|reviewer| normalize(&reviewer.id))
            .collect();
        let missing: Vec<_> = self
            .selected
            .iter()
            .filter(|user| !requested.contains(&user.normalized_id))
            .map(|user| user.id.as_str())
            .collect();
        if missing.is_empty()
            && let Some(review_requests) = current.review_requests
        {
            return Ok(ReviewersDispatch::AlreadyApplied(ReviewersUpdate {
                id,
                review_requests,
            }));
        }
        let post = self.mutation_request(&id, &missing);
        let submission = ReviewersSubmission {
            viewer: self.viewer,
            command_id: self.command_id,
            normalized_node_id: normalize(&id),
        };
        send(post);
        Ok(ReviewersDispatch::Submitted(submission))
    }

    fn mutation_request(&self, id: &str, missing: &[&str]) -> ViewerWritePost {
        let mut body = graphql_body(QUERY);
        body.push_str("\"id\":");
        append_json_string(&mut body, id);
        body.push_str(",\"users\":[");
        for (index, user) in missing.iter().enumerate() {
            if index != 0 {
                body.push(',');
            }
            append_json_string(&mut body, user);
        }
        body.push_str("]}}");
        ViewerWritePost {
            command_id: self.command_id,
            scope: self.viewer.scope,
            origin: self.origin.clone(),
            target: self.graphql_target.clone(),
            operation: "requestPullRequestReviewers",
            body: body.into_bytes(),
        }
    }
}

impl ReviewersSubmission {
    /// Requires the typed connection on the original node and credential lease.
    /// A lost or invalid acknowledgement completes the command as uncertain.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> ReviewersOutcome {
        let uncertain = ReviewersOutcome::Uncertain {
            command_id: self.command_id,
        };
        if self.viewer.check(&mut context, reads).is_err() {
            return uncertain;
        }
        match mutation_envelope(response) {
            Ok(envelope) => self
                .decode_update(&envelope, fields, normalize)
                .map_or(uncertain, ReviewersOutcome::Confirmed),
            Err(MutationFailure::Rejected(error)) => ReviewersOutcome::Rejected(error),
            Err(MutationFailure::Uncertain) => uncertain,
        }
    }

    fn decode_update(
        &self,
        envelope: &Value,
        fields: &impl DetailFields,
        normalize: &impl Fn(&str) -> String,
    ) -> Option<ReviewersUpdate> {
        let node = envelope
            .get("data")?
            .get("requestReviews")?
            .get("pullRequest")?;
        let id = node.get("id")?.as_str()?;
        if normalize(id) != self.normalized_node_id {
            return None;
        }
        let review_requests = decode_review_requests(node.get("reviewRequests")?, fields).ok()?;
        Some(ReviewersUpdate {
            id: id.into(),
            review_requests,
        })
    }
}
