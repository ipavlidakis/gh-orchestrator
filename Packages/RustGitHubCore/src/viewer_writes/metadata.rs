//! Writes to the assignees, labels, milestone, review requests and projects.

mod change;

pub use change::MetadataChange;

use super::{
    Errors, FileViewedGraphQlCode, MutationFailure, ViewerAuthority, ViewerWriteAdmissionError,
    ViewerWritePost, ViewerWriteRejection, ViewerWriteScope, ViewerWrites, mutation_response,
};
use crate::dashboard_details::DetailFields;
use crate::reads::{
    Clock, Completion, LARGE_RESPONSE_BYTES, Origin, ReadCoordinator, Response, Subscription,
    Transport, TransportFailure,
};
use crate::viewer::{
    ViewerEndpoints, ViewerFreshRead, ViewerReadError, matches_graphql_variables,
    matches_pull_request,
};
use change::Plan;

/// One metadata change with its private wire ID.
pub struct MetadataCommand {
    pub id: u128,
    pub change: MetadataChange,
}

/// A pre-dispatch failure. No mutation was submitted.
#[derive(Debug, Eq, PartialEq)]
pub enum MetadataFailure {
    Admission(ViewerWriteAdmissionError),
    InvalidSelection,
    /// GitHub has neither the expected nor the requested value.
    Stale,
    /// The viewer may not make this change, or GitHub cannot show the whole current value.
    Unavailable,
    UnexpectedCompletion,
    Read(ViewerReadError),
}

/// The fresh preflight and the cancelled subscriptions to deliver to their callers.
pub struct MetadataAdmission {
    pub preflight: Result<MetadataPreflight, MetadataFailure>,
    pub invalidated: Vec<Completion>,
}

pub struct MetadataPreflight {
    write: Write,
    subscription: Subscription,
    origin: Origin,
    target: String,
}

/// GitHub already has the requested value, or one POST was handed off.
pub enum MetadataDispatch {
    AlreadyApplied(MetadataUpdate),
    Submitted(MetadataSubmission),
}

pub struct MetadataSubmission {
    write: Write,
    node_id: String,
    origin: Origin,
    target: String,
}

/// The mutation result, or one fresh readback after an ambiguous response.
pub struct MetadataMutation {
    pub next: MetadataNext,
    pub invalidated: Vec<Completion>,
}

pub enum MetadataNext {
    Finished(MetadataOutcome),
    Readback(MetadataReadback),
}

pub struct MetadataReadback {
    write: Write,
    node_id: String,
    subscription: Subscription,
}

/// GitHub's confirmed value, as the JSON of the same fields that the reads return.
#[derive(Debug, Eq, PartialEq)]
pub struct MetadataUpdate(pub String);

#[derive(Debug, Eq, PartialEq)]
pub enum MetadataOutcome {
    Confirmed(MetadataUpdate),
    Rejected(ViewerWriteRejection),
    Uncertain { command_id: u128 },
}

struct Write {
    viewer: ViewerAuthority,
    command_id: u128,
    change: MetadataChange,
}

impl Write {
    /// Reads GitHub's current value again. A cached or joined reply could be stale.
    fn subscribe(
        &self,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> ViewerFreshRead {
        let request = self
            .change
            .read_request(endpoints, &self.viewer.address)
            .with_maximum_response_bytes(LARGE_RESPONSE_BYTES);
        let invalidated = reads.invalidate_authenticated(self.viewer.scope, |candidate| {
            candidate.origin == request.origin
                && candidate.target == request.target
                && matches_graphql_variables(candidate, &request.operation, |variables| {
                    matches_pull_request(variables, &self.viewer.address)
                })
        });
        ViewerFreshRead {
            subscription: reads
                .subscribe(self.viewer.scope, request)
                .map_err(ViewerReadError::Read),
            invalidated,
        }
    }

    fn uncertain(&self) -> MetadataOutcome {
        MetadataOutcome::Uncertain {
            command_id: self.command_id,
        }
    }
}

impl ViewerWrites {
    /// Reserves the command ID and reads GitHub's current value and permissions.
    pub fn begin_metadata(
        &mut self,
        command: MetadataCommand,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
    ) -> MetadataAdmission {
        let mut invalidated = Vec::new();
        let preflight = (|| {
            let viewer = self
                .check_command(command.id, &mut context, reads)
                .map_err(MetadataFailure::Admission)?;
            if !command.change.is_valid() {
                return Err(MetadataFailure::InvalidSelection);
            }
            self.commands.insert(command.id);
            let write = Write {
                viewer,
                command_id: command.id,
                change: command.change,
            };
            let fresh = write.subscribe(endpoints, reads);
            invalidated = fresh.invalidated;
            Ok(MetadataPreflight {
                subscription: fresh.subscription.map_err(MetadataFailure::Read)?,
                write,
                origin: endpoints.graphql_origin.clone(),
                target: endpoints.graphql_target.clone(),
            })
        })();
        MetadataAdmission {
            preflight,
            invalidated,
        }
    }
}

impl MetadataPreflight {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Checks the applied value, the displayed baseline and the fresh permission
    /// before it hands over the only POST.
    pub fn submit(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
        send: impl FnOnce(ViewerWritePost),
    ) -> Result<MetadataDispatch, MetadataFailure> {
        let write = self.write;
        write
            .viewer
            .check(&mut context, reads)
            .map_err(MetadataFailure::Admission)?;
        if completion.subscription != self.subscription || completion.scope != write.viewer.scope {
            return Err(MetadataFailure::UnexpectedCompletion);
        }
        let bytes = completion
            .result
            .map_err(|error| MetadataFailure::Read(ViewerReadError::Read(error)))?;
        let (node_id, body) = match write.change.plan(&bytes, fields)? {
            Plan::Applied(update) => return Ok(MetadataDispatch::AlreadyApplied(update)),
            Plan::Send { node_id, body } => (node_id, body),
        };
        send(ViewerWritePost {
            command_id: write.command_id,
            scope: write.viewer.scope,
            origin: self.origin.clone(),
            target: self.target.clone(),
            operation: write.change.operation(),
            body: body.into_bytes(),
        });
        Ok(MetadataDispatch::Submitted(MetadataSubmission {
            write,
            node_id,
            origin: self.origin,
            target: self.target,
        }))
    }
}

impl MetadataSubmission {
    /// Confirms the requested value on the original node. An ambiguous reply, or
    /// one without that value, admits one fresh read. The POST is never repeated.
    pub fn finish(
        self,
        response: Result<Response, TransportFailure>,
        mut context: ViewerWriteScope<'_>,
        endpoints: &ViewerEndpoints,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> MetadataMutation {
        let finished = |outcome| MetadataMutation {
            next: MetadataNext::Finished(outcome),
            invalidated: Vec::new(),
        };
        let write = self.write;
        if write.viewer.check(&mut context, reads).is_err()
            || self.origin != endpoints.graphql_origin
            || self.target != endpoints.graphql_target
        {
            return finished(write.uncertain());
        }
        match mutation_response(response, false) {
            Ok((envelope, Errors::None)) => {
                let action = envelope.get("data").and_then(|data| data.get("action"));
                let update = action
                    .and_then(|action| write.change.acknowledged(&self.node_id, action, fields));
                if let Some(update) = update {
                    return finished(MetadataOutcome::Confirmed(update));
                }
            }
            Ok((_, Errors::Rejected(failure))) => {
                let scope = write
                    .change
                    .scope()
                    .filter(|_| failure.code == Some(FileViewedGraphQlCode::InsufficientScopes));
                return finished(MetadataOutcome::Rejected(scope.map_or(
                    ViewerWriteRejection::GraphQlRejected,
                    ViewerWriteRejection::MissingScope,
                )));
            }
            Err(MutationFailure::Rejected(error)) => {
                return finished(MetadataOutcome::Rejected(error));
            }
            Ok((_, Errors::Ambiguous)) | Err(MutationFailure::Uncertain) => {}
        }
        let fresh = write.subscribe(endpoints, reads);
        MetadataMutation {
            next: match fresh.subscription {
                Ok(subscription) => MetadataNext::Readback(MetadataReadback {
                    write,
                    node_id: self.node_id,
                    subscription,
                }),
                Err(_) => MetadataNext::Finished(write.uncertain()),
            },
            invalidated: fresh.invalidated,
        }
    }
}

impl MetadataReadback {
    pub fn subscription(&self) -> Subscription {
        self.subscription
    }

    /// Resolves uncertainty only when GitHub now has the requested value.
    pub fn finish(
        self,
        completion: Completion,
        mut context: ViewerWriteScope<'_>,
        reads: &mut ReadCoordinator<impl Clock, impl Transport>,
        fields: &impl DetailFields,
    ) -> MetadataOutcome {
        let write = self.write;
        if completion.subscription != self.subscription
            || completion.scope != write.viewer.scope
            || write.viewer.check(&mut context, reads).is_err()
        {
            return write.uncertain();
        }
        completion
            .result
            .ok()
            .and_then(|bytes| write.change.observed(&self.node_id, &bytes, fields))
            .map_or(write.uncertain(), MetadataOutcome::Confirmed)
    }
}
