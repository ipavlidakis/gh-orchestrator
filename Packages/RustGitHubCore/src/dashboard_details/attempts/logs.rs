//! Separately lazy Actions job log preview planning.

mod preview;

use super::origin::Pin;
use super::{ActionsOrigin, ActionsReadError, ActionsReadResult, ActionsScopes};
use crate::reads::{Clock, LeaseId, Origin, ReadCoordinator, Transport};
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
    job_attempt: Option<i64>,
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
            job_attempt: job.attempt,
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
    RejectedRoute,
}

pub enum JobLogProgress {
    BoundedRequest(JobLogRequest),
    Finished(Result<JobLogPreview, JobLogError>),
}

enum State {
    Bounded {
        request: JobLogRequest,
        dispatched: bool,
    },
    Finished,
}

/// One independently lazy operation. Keep each operation and effect with
/// its original caller and use the existing bounded log response mechanism.
pub struct JobLogRead {
    selection: JobLogSelection,
    state: State,
}

impl JobLogRead {
    pub(super) fn start<C: Clock, T: Transport>(
        selection: &JobLogSelection,
        issuer: &Issuer,
        api_origin: &Origin,
        rest_base_path: &str,
        reads: &ReadCoordinator<C, T>,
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
        let base_path = rest_base_path.trim_end_matches('/');
        if api_origin.scheme() != "https"
            || (!base_path.is_empty() && !base_path.starts_with('/'))
            || base_path.contains(['?', '#', '\\'])
            || base_path.chars().any(char::is_control)
        {
            return Err(JobLogError::Unavailable);
        }
        let address = selection.origin.address();
        let api = JobLogRequest(Arc::new(JobLogHttpRequest::Api {
            origin: api_origin.clone(),
            target: format!(
                "{base_path}/repos/{}/{}/actions/jobs/{}/logs",
                address.owner, address.repository, selection.job_id
            ),
            lease,
        }));
        Ok(Self {
            selection: selection.clone(),
            state: State::Bounded {
                request: api,
                dispatched: false,
            },
        })
    }

    /// The pending effect, before its one-time admission.
    pub fn next_request(&self) -> Option<JobLogRequest> {
        match &self.state {
            State::Bounded {
                request,
                dispatched: false,
            } => Some(request.clone()),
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

    pub fn complete_bounded<C: Clock, T: Transport>(
        &mut self,
        request: &JobLogRequest,
        response: Result<JobLogResponse<'_>, BoundedLogFailure>,
        reads: &ReadCoordinator<C, T>,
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
                BoundedLogFailure::RejectedRoute => JobLogError::RedirectRejected,
            })?;
            if is_api {
                let storage = storage_request(response)?;
                self.state = State::Bounded {
                    request: storage.clone(),
                    dispatched: false,
                };
                Ok(JobLogProgress::BoundedRequest(storage))
            } else {
                Ok(JobLogProgress::Finished(Ok(storage_preview(response)?)))
            }
        });
        Some(progress.unwrap_or_else(|error| JobLogProgress::Finished(Err(error))))
    }

    /// Retire the operation and return any sent bounded effect for host cancellation.
    pub fn cancel(&mut self) -> Option<JobLogRequest> {
        match std::mem::replace(&mut self.state, State::Finished) {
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
