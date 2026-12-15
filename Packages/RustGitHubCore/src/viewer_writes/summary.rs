use super::ViewerAuthority;
use crate::dashboard_details::DetailFields;
use crate::reads::{Clock, Completion, ReadCoordinator, Subscription, Transport};
use crate::viewer::{
    SUMMARY_FIELDS, ViewerEndpoints, ViewerFreshRead, ViewerReadError, ViewerSummary,
    decode_summary, matches_graphql_variables, matches_pull_request, pull_request,
};

const PREFLIGHT: &str = "pullRequestWritePreflight";

pub(super) enum SummaryFailure {
    UnexpectedCompletion,
    Read(ViewerReadError),
}

impl ViewerAuthority {
    pub(super) fn subscribe_write_summary(
        &self,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        let invalidated = reads.invalidate_authenticated(self.scope, |request| {
            request.origin == endpoints.graphql_origin
                && request.target == endpoints.graphql_target
                && matches_graphql_variables(request, PREFLIGHT, |variables| {
                    matches_pull_request(variables, &self.address)
                })
        });
        let request = endpoints.graphql(&self.address, None, PREFLIGHT, SUMMARY_FIELDS);
        let subscription = reads
            .subscribe(self.scope, request)
            .map_err(ViewerReadError::Read);
        ViewerFreshRead {
            subscription,
            invalidated,
        }
    }

    pub(super) fn complete_write_summary(
        &self,
        subscription: Subscription,
        completion: Completion,
        fields: &impl DetailFields,
    ) -> Result<ViewerSummary, SummaryFailure> {
        if completion.scope != self.scope || completion.subscription != subscription {
            return Err(SummaryFailure::UnexpectedCompletion);
        }
        let bytes = completion
            .result
            .map_err(|error| SummaryFailure::Read(ViewerReadError::Read(error)))?;
        pull_request(&bytes, |pr| decode_summary(pr, fields)).map_err(SummaryFailure::Read)
    }
}
