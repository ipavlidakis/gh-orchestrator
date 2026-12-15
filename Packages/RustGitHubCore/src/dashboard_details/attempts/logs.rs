//! Separately lazy Actions job log preview planning.

mod preview;

use super::origin::Pin;
use super::{ActionsOrigin, ActionsReadError, ActionsReadResult, ActionsScopes};
use crate::dashboard_details::response::Decoder;
use crate::dashboard_details::{DetailEndpoints, DetailError, DetailFields};
use crate::reads::{
    Clock, Completion, LeaseId, Origin, ReadCoordinator, ReadError, ReadKind, ReadRequest,
    Subscription, Transport,
};
use std::fmt;
use std::sync::Arc;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_LINES: usize = 400;

#[derive(Clone, Debug)]
pub(super) struct Issuer(Arc<()>);

impl Default for Issuer {
    fn default() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for Issuer {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Issuer {}

/// An opaque selection for a completed job issued by direct Actions details.
/// The runtime can keep it with the original caller's scoped selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobLogSelection {
    issuer: Issuer,
    origin: ActionsOrigin,
    pin: Pin,
    run_id: i64,
    run_attempt: i64,
    job_id: i64,
}

impl JobLogSelection {
    pub(super) fn issue(
        issuer: &Issuer,
        origin: &ActionsOrigin,
        pin: &Pin,
        result: &ActionsReadResult,
    ) -> Option<Self> {
        let ActionsReadResult::Details {
            run,
            job: Some(job),
            ..
        } = result
        else {
            return None;
        };
        (job.status == "completed").then(|| Self {
            issuer: issuer.clone(),
            origin: origin.clone(),
            pin: pin.clone(),
            run_id: run.id,
            run_attempt: run.attempt,
            job_id: job.id,
        })
    }
}

/// Display-safe terminal failures for a lazy log read.
#[derive(Debug, Eq, PartialEq)]
pub enum JobLogError {
    AccessDenied,
    Expired,
    RedirectRejected,
    Unavailable,
    RequestFailed,
    Cancelled,
    Context(ActionsReadError),
}

impl From<ReadError> for JobLogError {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::HttpStatus(401 | 403) => Self::AccessDenied,
            ReadError::HttpStatus(404 | 410) => Self::Unavailable,
            ReadError::Cancelled => Self::Cancelled,
            error @ ReadError::RateLimited(_) => {
                Self::Context(ActionsReadError::Detail(DetailError::Read(error)))
            }
            _ => Self::RequestFailed,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobLogTruncation {
    Beginning,
    End,
}

/// Transient text for the original requester's log UI.
#[derive(Eq, PartialEq)]
pub struct JobLogPreview {
    pub text: String,
    pub truncation: Option<JobLogTruncation>,
}

impl fmt::Debug for JobLogPreview {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JobLogPreview")
            .field("text_bytes", &self.text.len())
            .field("truncation", &self.truncation)
            .finish()
    }
}

/// A single-use effect for the existing bounded response mechanism. Execute a
/// GET with redirects, cookies, ambient credentials, and persistence disabled.
/// On the API leg resolve only the supplied lease. On the storage leg start
/// with a fresh request and keep the signed URL out of telemetry and errors.
#[derive(Clone)]
pub struct JobLogRequest(Arc<JobLogHttpRequest>);

pub enum JobLogHttpRequest {
    Api {
        origin: Origin,
        target: String,
        lease: LeaseId,
    },
    Storage {
        signed_url: String,
    },
}

impl JobLogRequest {
    pub fn request(&self) -> &JobLogHttpRequest {
        &self.0
    }

    pub fn headers(&self) -> &'static [(&'static str, &'static str)] {
        match self.request() {
            JobLogHttpRequest::Api { .. } => &[
                ("Accept", "application/vnd.github+json"),
                ("X-GitHub-Api-Version", "2022-11-28"),
            ],
            JobLogHttpRequest::Storage { .. } => &[("Accept-Encoding", "identity")],
        }
    }

    /// The API leg consumes headers only. Read a storage body only on HTTP 200
    /// with an absent or accepted MIME type, stopping at the first excess byte.
    pub fn maximum_decoded_bytes(&self) -> usize {
        match self.request() {
            JobLogHttpRequest::Api { .. } => 0,
            JobLogHttpRequest::Storage { .. } => MAX_BODY_BYTES,
        }
    }

    fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One bounded response. Supply the platform's MIME type without parameters.
/// The preview borrows the transport's body and retains only its bounded text.
pub struct JobLogResponse<'a> {
    pub status: u16,
    pub location: Option<&'a str>,
    pub mime_type: Option<&'a str>,
    pub bytes: &'a [u8],
    pub truncated: bool,
}

pub enum BoundedLogFailure {
    Cancelled,
    Failed,
}

pub enum JobLogProgress {
    BoundedRequest(JobLogRequest),
    AwaitingRun,
    Finished(Result<JobLogPreview, JobLogError>),
}

enum State {
    Verify {
        subscription: Subscription,
        preview: Option<JobLogPreview>,
    },
    Bounded {
        request: JobLogRequest,
        dispatched: bool,
    },
    Finished,
}

/// One independently lazy operation. Route shared coordinator completions via
/// `complete_run`, and forward the bounded effects through the existing log
/// response mechanism. Keep each operation and effect with its original caller.
pub struct JobLogRead {
    selection: JobLogSelection,
    run_confirmation: ReadRequest,
    api: JobLogRequest,
    maximum_metadata_bytes: usize,
    state: State,
}

impl JobLogRead {
    pub(super) fn start<C: Clock, T: Transport>(
        selection: &JobLogSelection,
        issuer: &Issuer,
        endpoints: &DetailEndpoints,
        reads: &mut ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<Self, JobLogError> {
        let Some(lease) = selection.pin.scope.lease() else {
            return Err(JobLogError::Unavailable);
        };
        if &selection.issuer != issuer {
            return Err(JobLogError::Context(ActionsReadError::ExpiredReference));
        }
        selection
            .origin
            .revalidate(&selection.pin, reads, authorities)
            .map_err(JobLogError::Context)?;
        let base_path = endpoints.rest_base_path.trim_end_matches('/');
        if endpoints.rest_origin.scheme() != "https"
            || (!base_path.is_empty() && !base_path.starts_with('/'))
            || base_path.contains(['?', '#', '\\'])
            || base_path.chars().any(char::is_control)
        {
            return Err(JobLogError::Unavailable);
        }
        let address = selection.origin.address();
        let initial = endpoints.repository_read(
            address,
            format!("/actions/runs/{}", selection.run_id),
            "actionsLogVerifyRun",
        );
        let run_confirmation = ReadRequest::new(
            initial.origin.clone(),
            &initial.target,
            "actionsLogConfirmRun",
            ReadKind::Rest,
            None,
        )
        .with_header("Accept", "application/json");
        let api = JobLogRequest(Arc::new(JobLogHttpRequest::Api {
            origin: initial.origin.clone(),
            target: format!(
                "{base_path}/repos/{}/{}/actions/jobs/{}/logs",
                address.owner, address.repository, selection.job_id
            ),
            lease,
        }));
        let subscription = reads.subscribe(selection.pin.scope, initial)?;
        Ok(Self {
            selection: selection.clone(),
            run_confirmation,
            api,
            maximum_metadata_bytes: endpoints.maximum_response_bytes,
            state: State::Verify {
                subscription,
                preview: None,
            },
        })
    }

    pub fn subscription(&self) -> Option<Subscription> {
        match self.state {
            State::Verify { subscription, .. } => Some(subscription),
            _ => None,
        }
    }

    /// Recheck the origin and lease before publishing a deferred terminal.
    pub fn revalidate<C: Clock, T: Transport>(
        &self,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<(), JobLogError> {
        self.selection
            .origin
            .revalidate(&self.selection.pin, reads, authorities)
            .map_err(JobLogError::Context)
    }

    /// Recheck a bounded effect after any host suspension and immediately
    /// before dispatch. Admission consumes the permission to send that effect.
    pub fn admit_request<C: Clock, T: Transport>(
        &mut self,
        request: &JobLogRequest,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Result<(), JobLogError> {
        self.revalidate(reads, authorities)?;
        match &mut self.state {
            State::Bounded {
                request: current,
                dispatched,
            } if current.matches(request) && !*dispatched => {
                *dispatched = true;
                Ok(())
            }
            _ => Err(JobLogError::Cancelled),
        }
    }

    pub fn complete_run<C: Clock, T: Transport>(
        &mut self,
        completed: &Completion,
        reads: &ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
        fields: &impl DetailFields,
    ) -> Option<JobLogProgress> {
        if self.subscription() != Some(completed.subscription)
            || self.selection.pin.scope != completed.scope
        {
            return None;
        }
        let State::Verify { preview, .. } = std::mem::replace(&mut self.state, State::Finished)
        else {
            unreachable!()
        };
        let verified = self.revalidate(reads, authorities).and_then(|_| {
            let bytes = completed.result.as_deref().map_err(Clone::clone)?;
            let decoder = Decoder {
                fields,
                max_bytes: self.maximum_metadata_bytes,
            };
            let run = decoder
                .direct_run(bytes)
                .map_err(|_| JobLogError::RequestFailed)?;
            if run.value.id != self.selection.run_id
                || !run.head.eq_ignore_ascii_case(&self.selection.pin.head)
            {
                return Err(JobLogError::Context(ActionsReadError::RunChanged));
            }
            if run.value.attempt != self.selection.run_attempt {
                return Err(JobLogError::Context(ActionsReadError::AttemptChanged {
                    expected: self.selection.run_attempt,
                    actual: run.value.attempt,
                }));
            }
            Ok(())
        });
        Some(match (verified, preview) {
            (Err(error), _) => JobLogProgress::Finished(Err(error)),
            (Ok(()), Some(preview)) => JobLogProgress::Finished(Ok(preview)),
            (Ok(()), None) => {
                self.state = State::Bounded {
                    request: self.api.clone(),
                    dispatched: false,
                };
                JobLogProgress::BoundedRequest(self.api.clone())
            }
        })
    }

    pub fn complete_bounded<C: Clock, T: Transport>(
        &mut self,
        request: &JobLogRequest,
        response: Result<JobLogResponse<'_>, BoundedLogFailure>,
        reads: &mut ReadCoordinator<C, T>,
        authorities: ActionsScopes<'_>,
    ) -> Option<JobLogProgress> {
        let State::Bounded {
            request: current,
            dispatched: true,
        } = &self.state
        else {
            return None;
        };
        if !current.matches(request) {
            return None;
        }
        let is_api = matches!(request.request(), JobLogHttpRequest::Api { .. });
        self.state = State::Finished;
        let progress = self.revalidate(reads, authorities).and_then(|_| {
            let response = response.map_err(|error| match error {
                BoundedLogFailure::Cancelled => JobLogError::Cancelled,
                BoundedLogFailure::Failed => JobLogError::RequestFailed,
            })?;
            if is_api {
                let storage = storage_request(response)?;
                self.state = State::Bounded {
                    request: storage.clone(),
                    dispatched: false,
                };
                Ok(JobLogProgress::BoundedRequest(storage))
            } else {
                let preview = storage_preview(response)?;
                let subscription =
                    reads.subscribe(self.selection.pin.scope, self.run_confirmation.clone())?;
                self.state = State::Verify {
                    subscription,
                    preview: Some(preview),
                };
                Ok(JobLogProgress::AwaitingRun)
            }
        });
        Some(progress.unwrap_or_else(|error| JobLogProgress::Finished(Err(error))))
    }

    /// Retire the operation and cancel its coordinator subscription. Return
    /// any bounded effect so the host can cancel that task as well.
    pub fn cancel<C: Clock, T: Transport>(
        &mut self,
        reads: &mut ReadCoordinator<C, T>,
    ) -> Option<JobLogRequest> {
        match std::mem::replace(&mut self.state, State::Finished) {
            State::Verify { subscription, .. } => {
                reads.cancel(subscription);
                None
            }
            State::Bounded {
                request,
                dispatched,
            } => dispatched.then_some(request),
            State::Finished => None,
        }
    }
}

fn storage_request(response: JobLogResponse<'_>) -> Result<JobLogRequest, JobLogError> {
    match response.status {
        302 => {}
        401 | 403 => return Err(JobLogError::AccessDenied),
        404 | 410 => return Err(JobLogError::Unavailable),
        _ => return Err(JobLogError::RequestFailed),
    }
    let signed_url = response
        .location
        .and_then(preview::allowed_storage_url)
        .ok_or(JobLogError::RedirectRejected)?
        .to_owned();
    Ok(JobLogRequest(Arc::new(JobLogHttpRequest::Storage {
        signed_url,
    })))
}

fn storage_preview(response: JobLogResponse<'_>) -> Result<JobLogPreview, JobLogError> {
    match response.status {
        200 => preview::preview(response.bytes, response.mime_type, response.truncated),
        401 | 403 | 410 => Err(JobLogError::Expired),
        404 => Err(JobLogError::Unavailable),
        300..=399 => Err(JobLogError::RedirectRejected),
        _ => Err(JobLogError::RequestFailed),
    }
}
