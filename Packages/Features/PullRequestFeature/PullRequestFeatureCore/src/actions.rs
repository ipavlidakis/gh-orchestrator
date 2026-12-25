use crate::{
    state::State,
    wire::{ActionsReference, Address, Check, CheckScope},
};
use gh_backend::dashboard::milliseconds;
use gh_models::{
    checks::{CheckEntry, CheckStatus, short_context},
    dashboard::BackendFailure,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Run {
        id: u64,
        attempt: Option<u64>,
    },
    Job {
        id: u64,
        run: Option<u64>,
        attempt: Option<u64>,
    },
}

impl Target {
    fn parse(url: &str, address: &Address) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let (host, rest) = rest.split_once('/')?;
        if !scheme.eq_ignore_ascii_case("https")
            || !(host.eq_ignore_ascii_case("github.com")
                || host.eq_ignore_ascii_case("github.com:443"))
        {
            return None;
        }
        let path = rest.split(['?', '#']).next()?;
        let parts: Vec<_> = path.split('/').collect();
        let [owner, repo, tail @ ..] = parts.as_slice() else {
            return None;
        };
        if !owner.eq_ignore_ascii_case(&address.owner)
            || !repo.eq_ignore_ascii_case(&address.repository)
        {
            return None;
        }
        let id = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| s.parse::<u64>().ok())
                .flatten()
                .filter(|n| (1..=i64::MAX as u64).contains(n))
        };
        match tail {
            ["runs", job] => Some(Self::Job {
                id: id(job)?,
                run: None,
                attempt: None,
            }),
            ["runs", run, "job" | "jobs", job] | ["actions", "runs", run, "job" | "jobs", job] => {
                Some(Self::Job {
                    id: id(job)?,
                    run: Some(id(run)?),
                    attempt: None,
                })
            }
            [
                "actions",
                "runs",
                run,
                "attempts",
                attempt,
                "job" | "jobs",
                job,
            ] => Some(Self::Job {
                id: id(job)?,
                run: Some(id(run)?),
                attempt: Some(id(attempt)?),
            }),
            ["actions", "runs", run] => Some(Self::Run {
                id: id(run)?,
                attempt: None,
            }),
            ["actions", "runs", run, "attempts", attempt] => Some(Self::Run {
                id: id(run)?,
                attempt: Some(id(attempt)?),
            }),
            _ => None,
        }
    }

    fn wire(&self) -> Value {
        match self {
            Self::Run { id, .. } => json!({"run":{"id":id}}),
            Self::Job { id, run, .. } => json!({"job":{"id":id,"runID":run}}),
        }
    }
}

/// The run and attempt explicitly identified by the original check URL.
pub fn workflow_run(state: &State, check: &Check) -> Option<(u64, Option<u64>)> {
    if check.check_suite.as_ref()?.app.as_ref()?.slug.as_deref() != Some("github-actions") {
        return None;
    }
    let address = &state.link.address;
    let address = Address {
        owner: address.repository.owner().into(),
        repository: address.repository.name().into(),
        number: address.number,
    };
    match Target::parse(check.details_url.as_deref()?, &address)? {
        Target::Run { id, attempt }
        | Target::Job {
            run: Some(id),
            attempt,
            ..
        } => Some((id, attempt)),
        Target::Job { run: None, .. } => None,
    }
}

#[derive(Clone)]
pub struct Request {
    pub token: Uuid,
    reference: ActionsReference,
    check: String,
    name: String,
    pub url: String,
    pub target: Target,
}

pub struct Selection {
    pub request: Request,
    pub result: Option<Result<CheckEntry, BackendFailure>>,
}

impl Request {
    pub fn for_check(state: &State, check: &Check) -> Option<Self> {
        let reference = state.checks.actions_reference.as_ref()?;
        let CheckScope::PullRequest(scope) = &reference.scope;
        let address = &state.link.address;
        if reference.address.number != address.number
            || !reference
                .address
                .owner
                .eq_ignore_ascii_case(address.repository.owner())
            || !reference
                .address
                .repository
                .eq_ignore_ascii_case(address.repository.name())
            || scope.address != reference.address
            || !state
                .checks
                .head
                .as_ref()?
                .eq_ignore_ascii_case(&reference.head)
            || state
                .summary
                .as_ref()
                .and_then(|summary| summary.head_ref_oid.as_ref())
                .is_some_and(|head| !head.eq_ignore_ascii_case(&reference.head))
            || state.errors.contains_key(&super::state::Resource::Checks)
            || !check_status(check).is_failure()
            || check.check_suite.as_ref()?.app.as_ref()?.slug.as_deref() != Some("github-actions")
        {
            return None;
        }
        let url = check.details_url.as_ref()?;
        Some(Self {
            token: Uuid::nil(),
            reference: reference.clone(),
            check: check_key(check),
            name: check.name.clone(),
            url: url.clone(),
            target: Target::parse(url, &reference.address)?,
        })
    }

    pub fn wire(&self) -> Value {
        json!({"read":{"_0":{"actionsFeature":{"_0":{"details":{
            "_0":{"viewer":{"_0":self.reference}},"target":self.target.wire()
        }}}}}})
    }

    pub fn same_occurrence(&self, other: &Self) -> bool {
        self.reference == other.reference && self.check == other.check && self.url == other.url
    }

    pub fn decode(&self, value: Value) -> Result<CheckEntry, BackendFailure> {
        let receipt: Receipt =
            serde_json::from_value(value).map_err(|_| BackendFailure::Unavailable)?;
        if receipt.selection.address != self.reference.address {
            return Err(BackendFailure::StaleReference);
        }
        let data = receipt.presentation;
        let (status, conclusion) = match self.target {
            Target::Job { id, run, attempt }
                if data.job_id == Some(id)
                    && run.is_none_or(|run| data.run_id == run)
                    && attempt.is_none_or(|attempt| data.job_attempt == Some(attempt)) =>
            {
                (
                    data.job_status.as_deref().unwrap_or_default(),
                    data.job_conclusion.as_deref(),
                )
            }
            Target::Run { id, attempt }
                if data.run_id == id
                    && attempt.is_none_or(|attempt| data.run_attempt == attempt) =>
            {
                (&*data.run_status, data.run_conclusion.as_deref())
            }
            _ => return Err(BackendFailure::StaleReference),
        };
        let summary = data.job_summary.unwrap_or_default();
        let context = summary
            .failed_step
            .and_then(|step| short_context(&format!("Failed step · {step}")));
        Ok(CheckEntry {
            name: summary.name.unwrap_or_else(|| self.name.clone()),
            status: CheckStatus::from_github(status, conclusion),
            started_at_ms: summary.started_at.map(milliseconds),
            finished_at_ms: summary.completed_at.map(milliseconds),
            context,
            // The original check row retains its exact URL. No secondary URL is needed
            // in the expansion, where the read may report a different workflow attempt.
            url: None,
        })
    }
}

#[derive(Deserialize)]
struct Receipt {
    #[serde(rename = "_0")]
    selection: ReceiptSelection,
    #[serde(rename = "_1")]
    presentation: Presentation,
}

#[derive(Deserialize)]
struct ReceiptSelection {
    address: Address,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Presentation {
    #[serde(rename = "runID")]
    run_id: u64,
    run_attempt: u64,
    run_status: String,
    run_conclusion: Option<String>,
    #[serde(rename = "jobID")]
    job_id: Option<u64>,
    job_attempt: Option<u64>,
    job_status: Option<String>,
    job_conclusion: Option<String>,
    job_summary: Option<JobSummary>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct JobSummary {
    name: Option<String>,
    started_at: Option<f64>,
    completed_at: Option<f64>,
    failed_step: Option<String>,
}

fn check_key(check: &Check) -> String {
    check.id.clone().unwrap_or_else(|| check.name.clone())
}

pub fn check_status(check: &Check) -> CheckStatus {
    CheckStatus::from_github(&check.status, check.conclusion.as_deref())
}

pub fn current(state: &State, request: &Request) -> bool {
    state.checks.rows.rows.iter().any(|check| {
        check_key(check) == request.check
            && check.details_url.as_deref() == Some(request.url.as_str())
            && Request::for_check(state, check)
                .is_some_and(|current| request.same_occurrence(&current))
    })
}

/// Toggles the exact check occurrence and reports whether to issue a read.
pub fn toggle_details(state: &mut State, request: &Request) -> (bool, bool) {
    if !details_available(state, request) {
        return (false, false);
    }
    let closing = state
        .checks
        .details
        .as_ref()
        .is_some_and(|selected| selected.request.same_occurrence(request));
    state.checks.details = (!closing).then(|| Selection {
        request: request.clone(),
        result: None,
    });
    (true, !closing)
}

/// Applies a response if the original selection still owns its request token.
pub fn complete_details(
    state: &mut State,
    request: &Request,
    result: Result<Value, BackendFailure>,
) -> bool {
    if !details_available(state, request) {
        return false;
    }
    let Some(selected) = state
        .checks
        .details
        .as_mut()
        .filter(|selected| selected.request.token == request.token)
    else {
        return false;
    };
    selected.result = Some(result.and_then(|payload| request.decode(payload)));
    true
}

fn details_available(state: &State, request: &Request) -> bool {
    use gh_presentation::Section;
    matches!(state.section, Section::Checks | Section::Conversation) && current(state, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_presentation::Link;

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const URL: &str =
        "https://github.com/Example/repo/actions/runs/918/attempts/2/job/49?view=%2f#step:4:21";

    fn state() -> State {
        let mut state =
            State::new(Link::parse("https://github.com/example/repo/pull/42/checks").unwrap());
        let address = json!({"owner":"example","repository":"repo","number":42});
        state.checks.head = Some(HEAD.into());
        state.checks.actions_reference = Some(
            serde_json::from_value(json!({
                "incarnation":"00000000-0000-0000-0000-000000000001",
                "generation":{"account":"00000000-0000-0000-0000-000000000002",
                    "configuration":"00000000-0000-0000-0000-000000000003","epoch":1},
                "scope":{"pullRequest":{"_0":address}}, "address":address, "head":HEAD,
                "id":"00000000-0000-0000-0000-000000000004"
            }))
            .unwrap(),
        );
        state.checks.rows.rows.push(serde_json::from_value(json!({
            "id":"job-49","name":"Integration tests","status":"COMPLETED","conclusion":"FAILURE",
            "detailsUrl":URL,"checkSuite":{"app":{"slug":"github-actions"}}
        })).unwrap());
        state
    }

    #[test]
    fn exact_job_link_and_its_own_attempt_survive_newer_workflow_and_missing_metadata() {
        let state = state();
        let request = Request::for_check(&state, &state.checks.rows.rows[0]).unwrap();
        assert_eq!(request.url, URL);
        assert_eq!(
            request
                .wire()
                .pointer("/read/_0/actionsFeature/_0/details/target"),
            Some(&json!({"job":{"id":49,"runID":918}})),
        );
        let mut payload = json!({
            "_0":{"address":{"owner":"example","repository":"repo","number":42}},
            "_1":{"runID":918,"runAttempt":3,"runStatus":"completed","jobID":49,"jobAttempt":2,
                "jobStatus":"completed","jobConclusion":"failure","jobSummary":{"name":"Integration tests",
                    "startedAt":1.0,"completedAt":46.0,"failedStep":"Run integration tests"}}
        });
        let detail = request.decode(payload.clone()).unwrap();
        assert_eq!(detail.status, CheckStatus::Failed);
        assert_eq!(detail.elapsed_seconds(), Some(45));
        assert_eq!(
            detail.context.as_deref(),
            Some("Failed step · Run integration tests")
        );
        payload["_1"]["jobSummary"] = Value::Null;
        let detail = request.decode(payload.clone()).unwrap();
        assert_eq!(detail.elapsed_seconds(), None);
        assert_eq!(detail.context, None);
        payload["_1"]["jobAttempt"] = json!(3);
        assert_eq!(request.decode(payload), Err(BackendFailure::StaleReference));
    }

    #[test]
    fn check_occurrence_is_retired_by_reference_head_and_account_changes() {
        let mut state = state();
        let request = Request::for_check(&state, &state.checks.rows.rows[0]).unwrap();
        assert!(current(&state, &request));
        let issued = state.checks.actions_reference.clone();
        state
            .checks
            .actions_reference
            .as_mut()
            .unwrap()
            .generation
            .account = Uuid::new_v4();
        assert!(!current(&state, &request));
        state.checks.actions_reference = issued;
        state.checks.head = Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into());
        assert!(!current(&state, &request));
    }
    #[test]
    fn conversation_accepts_only_the_current_details_selection() {
        use gh_presentation::Section;
        let mut state = state();
        state.select_section(Section::Conversation);
        let mut first = Request::for_check(&state, &state.checks.rows.rows[0]).unwrap();
        first.token = Uuid::new_v4();
        assert_eq!(toggle_details(&mut state, &first), (true, true));
        assert!(complete_details(
            &mut state,
            &first,
            Err(BackendFailure::Unavailable)
        ));
        assert!(matches!(
            state.checks.details.as_ref().unwrap().result,
            Some(Err(BackendFailure::Unavailable))
        ));

        state.select_section(Section::Files);
        assert_eq!(toggle_details(&mut state, &first), (false, false));
        assert!(!complete_details(
            &mut state,
            &first,
            Err(BackendFailure::Unavailable)
        ));
        state.select_section(Section::Conversation);
        let mut second = first.clone();
        second.token = Uuid::new_v4();
        assert_eq!(toggle_details(&mut state, &second), (true, true));
        assert!(!complete_details(
            &mut state,
            &first,
            Err(BackendFailure::Unavailable)
        ));
        assert!(state.checks.details.as_ref().unwrap().result.is_none());
        assert_eq!(toggle_details(&mut state, &second), (true, false));
        assert!(!complete_details(
            &mut state,
            &second,
            Err(BackendFailure::Unavailable)
        ));
    }
}
