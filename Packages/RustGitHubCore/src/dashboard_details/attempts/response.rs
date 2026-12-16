use super::{ActionsJobDetails, ActionsRunDetails};
use crate::dashboard_details::response::{
    Decoder, object, optional, pull_request, require_head, required, text,
};
use crate::dashboard_details::{DetailError, DetailFields};
use crate::json::{Value, swift_integer};

pub(super) struct Bound<T> {
    pub head: String,
    pub value: T,
}

impl<F: DetailFields> Decoder<'_, F> {
    pub(in crate::dashboard_details::attempts) fn direct_job(
        &self,
        bytes: &[u8],
    ) -> Result<Bound<ActionsJobDetails>, DetailError> {
        let node = self.parse(bytes)?;
        let steps = optional(&node, "steps", Value::as_array)?.unwrap_or_default();
        let mut failed_step = None;
        for step in steps {
            if matches!(
                text(step, "conclusion")?.as_deref(),
                Some("failure" | "timed_out" | "action_required" | "startup_failure")
            ) {
                if let Some(name) = text(step, "name")? {
                    failed_step = Some(name.chars().take(160).collect());
                    break;
                }
            }
        }
        Ok(Bound {
            head: required(&node, "head_sha", Value::as_str)?.to_owned(),
            value: ActionsJobDetails {
                id: required(&node, "id", swift_integer)?,
                run_id: required(&node, "run_id", swift_integer)?,
                attempt: optional(&node, "run_attempt", swift_integer)?,
                status: required(&node, "status", Value::as_str)?.to_owned(),
                conclusion: text(&node, "conclusion")?,
                url: self.url(&node, "html_url")?,
                name: text(&node, "name")?.map(|name| name.chars().take(160).collect()),
                started_at: self.date(&node, "started_at")?,
                completed_at: self.date(&node, "completed_at")?,
                failed_step,
            },
        })
    }

    pub(in crate::dashboard_details::attempts) fn direct_run(
        &self,
        bytes: &[u8],
    ) -> Result<Bound<ActionsRunDetails>, DetailError> {
        let node = self.parse(bytes)?;
        Ok(Bound {
            head: required(&node, "head_sha", Value::as_str)?.to_owned(),
            value: ActionsRunDetails {
                id: required(&node, "id", swift_integer)?,
                attempt: required(&node, "run_attempt", swift_integer)?,
                created_at: self
                    .date(&node, "created_at")?
                    .ok_or(DetailError::InvalidResponse("created_at"))?,
                status: required(&node, "status", Value::as_str)?.to_owned(),
                conclusion: text(&node, "conclusion")?,
                url: self.url(&node, "html_url")?,
            },
        })
    }

    pub(in crate::dashboard_details::attempts) fn actions_access(
        &self,
        bytes: &[u8],
        head: &str,
    ) -> Result<bool, DetailError> {
        let response = self.parse(bytes)?;
        let pull = pull_request(&response).map_err(|error| match error {
            DetailError::MissingPullRequest => DetailError::ChangedHead,
            other => other,
        })?;
        let permission = match optional(pull, "repository", object)? {
            Some(repo) => optional(repo, "viewerPermission", Value::as_str)?,
            None => None,
        };
        require_head(pull, head)?;
        Ok(matches!(permission, Some("WRITE" | "MAINTAIN" | "ADMIN")))
    }
}
