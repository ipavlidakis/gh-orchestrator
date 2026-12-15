//! Reuses the signed Actions read authority and exact-attempt paging for writes.

use super::{ActionsOrigin, ActionsReadError, ActionsScopes, AttemptPager};
use crate::actions_writes::{RetryAccess, RetryRun};
use crate::dashboard::DashboardAddress;
use crate::dashboard_details::response::{Decoder, object, optional, pull_request};
use crate::dashboard_details::{DetailEndpoints, DetailError, DetailFields};
use crate::json::Value;
use crate::reads::{Clock, ReadCoordinator, ReadRequest, ReadScope, Transport};

/// Resolve the original occurrence through the same authority as diagnostics.
pub fn origin_scope<C: Clock, T: Transport>(
    origin: &ActionsOrigin,
    reads: &ReadCoordinator<C, T>,
    authorities: ActionsScopes<'_>,
) -> Result<ReadScope, ActionsReadError> {
    Ok(origin.resolve(reads, authorities)?.scope)
}

pub fn initial_run(
    endpoints: &DetailEndpoints,
    address: &DashboardAddress,
    id: i64,
) -> ReadRequest {
    endpoints.repository_read(address, format!("/actions/runs/{id}"), "actionsCheckRun")
}

pub fn fresh_access(endpoints: &DetailEndpoints, address: &DashboardAddress) -> ReadRequest {
    endpoints.pull_request_query(
        address,
        "confirmActionsRetryAccess",
        "headRefOid repository { viewerPermission }",
    )
}

pub fn decode_run(
    bytes: &[u8],
    fields: &impl DetailFields,
    max_bytes: usize,
) -> Result<RetryRun, ActionsReadError> {
    let run = Decoder { fields, max_bytes }.direct_run(bytes)?;
    Ok(RetryRun {
        details: run.value,
        head: run.head,
    })
}

pub fn decode_access(
    bytes: &[u8],
    fields: &impl DetailFields,
    max_bytes: usize,
) -> Result<RetryAccess, ActionsReadError> {
    let decoded = Decoder { fields, max_bytes }.parse(bytes)?;
    let pull = match pull_request(&decoded) {
        Ok(pull) => pull,
        Err(DetailError::MissingPullRequest) => {
            return Ok(RetryAccess {
                head: None,
                permission: None,
            });
        }
        Err(error) => return Err(error.into()),
    };
    let head = optional(pull, "headRefOid", Value::as_str)?.map(str::to_owned);
    let permission = match optional(pull, "repository", object)? {
        Some(repo) => optional(repo, "viewerPermission", Value::as_str)?.map(str::to_owned),
        None => None,
    };
    Ok(RetryAccess { head, permission })
}

/// Confirms completed membership only after the whole bounded exact-attempt list.
pub struct RetryJobPages {
    pager: AttemptPager,
    run: i64,
    attempt: i64,
    job: i64,
}

impl RetryJobPages {
    pub fn new(maximum_pages: usize, run: i64, attempt: i64, job: i64) -> Self {
        Self {
            pager: AttemptPager::new(maximum_pages),
            run,
            attempt,
            job,
        }
    }

    pub fn request(&self, endpoints: &DetailEndpoints, address: &DashboardAddress) -> ReadRequest {
        let path = self.pager.path_for(self.run, self.attempt);
        endpoints.repository_read(address, path, "listWorkflowRunJobs")
    }

    /// Return None while more pages are required. Duplicate, incomplete, and
    /// over-limit pages use the same typed failures as the Actions reader.
    pub fn receive(
        &mut self,
        bytes: &[u8],
        fields: &impl DetailFields,
        max_bytes: usize,
    ) -> Result<Option<bool>, ActionsReadError> {
        let page = Decoder { fields, max_bytes }.jobs(bytes)?;
        Ok(self.pager.accept(page)?.then(|| {
            self.pager
                .jobs
                .iter()
                .any(|job| job.id == self.job && job.status == "completed")
        }))
    }
}

impl AttemptPager {
    pub(super) fn path_for(&self, run: i64, attempt: i64) -> String {
        let base = format!("/actions/runs/{run}/attempts/{attempt}/jobs");
        if self.page == 1 {
            base
        } else {
            format!("{base}?page={}", self.page)
        }
    }
}
