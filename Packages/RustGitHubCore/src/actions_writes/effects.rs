use super::{Receipt, RetryError, head};
use crate::dashboard::DashboardAddress;
use crate::dashboard_details::attempts::{ActionsReadError, ActionsRunDetails};
use crate::json::{Value, swift_integer};
use crate::reads::{
    Clock, Completion, ReadCoordinator, ReadError, ReadRequest, ReadScope, Transport,
};

/// Distinguishes the initial coordinated lookup from the two uncached uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunRead {
    Preflight,
    /// Validate the run immediately before submitting a command.
    Current,
    /// Observe the original run after an uncertain command reply.
    Confirmation,
}

impl RunRead {
    /// The uncached GET bypasses retention, validators, coalescing, and automatic retries.
    pub fn is_uncached(self) -> bool {
        self != Self::Preflight
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryPost {
    Job(i64),
    FailedJobs(i64),
}

/// Only these authenticated effects may be issued by the Actions command driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryEffectRequest {
    GetRun {
        id: i64,
        mode: RunRead,
    },
    /// Bounded `listWorkflowRunJobs` for this exact attempt. Return membership
    /// only after the complete successful page sequence, with status `completed`.
    CheckOriginalJob {
        run_id: i64,
        attempt: i64,
        job_id: i64,
    },
    /// A fresh `confirmActionsRetryAccess` query for this PR. Select
    /// `headRefOid repository { viewerPermission }`. Do not reuse display data
    /// or join a previously started permission query.
    RefreshAccess,
    /// One empty-body REST POST. Disable redirects and automatic resubmission.
    Post(RetryPost),
}

/// Local routing identity for one effect. Only the driver issues it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryEffectId {
    pub(super) command: u128,
    pub(super) sequence: u64,
}

/// A typed adapter request with its issuing lease and repository address.
#[derive(Debug)]
pub struct RetryEffect {
    id: RetryEffectId,
    scope: ReadScope,
    address: DashboardAddress,
    request: RetryEffectRequest,
}

impl RetryEffect {
    pub(super) fn new(
        id: RetryEffectId,
        scope: ReadScope,
        address: &DashboardAddress,
        request: RetryEffectRequest,
    ) -> Self {
        Self {
            id,
            scope,
            address: address.clone(),
            request,
        }
    }

    pub fn id(&self) -> RetryEffectId {
        self.id
    }

    pub fn scope(&self) -> ReadScope {
        self.scope
    }

    pub fn address(&self) -> &DashboardAddress {
        &self.address
    }

    pub fn request(&self) -> RetryEffectRequest {
        self.request
    }

    /// GitHub REST path for a fixed single request. The adapter supplies the
    /// installed origin and base. Paging and GraphQL use their typed adapters.
    pub fn rest_path(&self) -> Option<String> {
        let suffix = match self.request {
            RetryEffectRequest::GetRun { id, .. } => format!("runs/{id}"),
            RetryEffectRequest::Post(RetryPost::Job(id)) => format!("jobs/{id}/rerun"),
            RetryEffectRequest::Post(RetryPost::FailedJobs(id)) => {
                format!("runs/{id}/rerun-failed-jobs")
            }
            _ => return None,
        };
        Some(format!(
            "/repos/{}/{}/actions/{suffix}",
            self.address.owner, self.address.repository
        ))
    }
}

pub struct RetryRun {
    pub details: ActionsRunDetails,
    pub head: String,
}

pub struct RetryAccess {
    pub head: Option<String>,
    pub permission: Option<String>,
}

/// Typed wire outcomes from the installed adapter. POST reports status and any
/// classified authentication/throttle or transport failure; the body is unused.
pub enum RetryEffectResponse {
    Run(Result<RetryRun, ActionsReadError>),
    OriginalJob(Result<bool, ActionsReadError>),
    Access(Result<RetryAccess, ActionsReadError>),
    Post(Result<u16, ReadError>),
}

impl RetryEffectResponse {
    pub(super) fn run(self) -> Result<RetryRun, RetryError> {
        match self {
            Self::Run(result) => result.map_err(RetryError::Read),
            _ => Err(RetryError::UnexpectedEffectResponse),
        }
    }

    pub(super) fn original_job(self) -> Result<bool, RetryError> {
        match self {
            Self::OriginalJob(result) => result.map_err(RetryError::Read),
            _ => Err(RetryError::UnexpectedEffectResponse),
        }
    }

    pub(super) fn access(self) -> Result<RetryAccess, RetryError> {
        match self {
            Self::Access(result) => result.map_err(RetryError::Read),
            _ => Err(RetryError::UnexpectedEffectResponse),
        }
    }

    pub(super) fn post(self, post: RetryPost, command: u128) -> Result<(), RetryError> {
        let Self::Post(response) = self else {
            return Err(RetryError::UnexpectedEffectResponse);
        };
        let status = match response {
            Ok(status) | Err(ReadError::HttpStatus(status)) => status,
            Err(ReadError::RateLimited(limit)) => return Err(RetryError::RateLimited(limit)),
            Err(ReadError::Cancelled) => return Err(RetryError::Cancelled),
            Err(_) => return Err(RetryError::Uncertain { command }),
        };
        match post {
            RetryPost::Job(_) if (200..300).contains(&status) => Ok(()),
            RetryPost::Job(_) if status == 401 => Err(RetryError::SignedOut),
            RetryPost::Job(_) if status < 500 => Err(RetryError::PostStatus(status)),
            RetryPost::FailedJobs(_) if status == 201 => Ok(()),
            RetryPost::FailedJobs(_) if matches!(status, 401 | 403) => {
                Err(RetryError::RetryNotPermitted)
            }
            _ => Err(RetryError::Uncertain { command }),
        }
    }
}

/// Read invalidation produced only by a successful upstream POST. Keep the
/// original lease and apply it through the same shared read coordinator.
#[derive(Debug)]
pub struct RetryAccepted {
    scope: ReadScope,
    address: DashboardAddress,
    head: String,
    run_id: i64,
}

impl RetryAccepted {
    pub(super) fn new(entry: &Receipt) -> Self {
        Self {
            scope: entry.binding.scope,
            address: entry.binding.origin.address().clone(),
            head: head(&entry.binding.origin).to_ascii_lowercase(),
            run_id: entry.run_id(),
        }
    }

    /// Remove affected cached reads and cancel their in-flight subscriptions.
    /// Route the resulting completions through the existing read dispatch.
    pub fn invalidate<C: Clock, T: Transport>(
        self,
        reads: &mut ReadCoordinator<C, T>,
    ) -> Vec<Completion> {
        let repo = format!(
            "/repos/{}/{}",
            self.address.owner.to_ascii_lowercase(),
            self.address.repository.to_ascii_lowercase()
        );
        let commit = format!("{repo}/commits/{}", self.head);
        let run = format!("{repo}/actions/runs/{}", self.run_id);
        reads.invalidate_authenticated(self.scope, |request| {
            let (path, query) = request
                .target
                .split_once('?')
                .unwrap_or((&request.target, ""));
            let path = path.to_ascii_lowercase();
            match request.operation.as_str() {
                "pullRequestChecks" | "dashboardChecksFallback" => {
                    checks_match(request, &self.address)
                }
                "dashboardCheckRuns" => path.ends_with(&format!("{commit}/check-runs")),
                "dashboardCommitStatuses" => path.ends_with(&format!("{commit}/status")),
                "listWorkflowRunJobs" => path.ends_with(&format!("{run}/jobs")),
                "actionsCheckRun" => path.ends_with(&run),
                "dashboardWorkflowRuns" => {
                    path.ends_with(&format!("{repo}/actions/runs"))
                        && query.split('&').any(|param| {
                            param.strip_prefix("head_sha=") == Some(self.head.as_str())
                        })
                }
                _ => false,
            }
        })
    }
}

fn checks_match(request: &ReadRequest, address: &DashboardAddress) -> bool {
    let Some(body) = &request.body else {
        return false;
    };
    let Ok(payload) = crate::json::parse(body, body.len()) else {
        return false;
    };
    let Some(variables) = payload.get("variables") else {
        return false;
    };
    let same = |field, expected: &str| {
        variables
            .get(field)
            .and_then(Value::as_str)
            .is_some_and(|value| value.eq_ignore_ascii_case(expected))
    };
    same("owner", &address.owner)
        && same("name", &address.repository)
        && variables.get("number").and_then(swift_integer) == Some(address.number)
}
