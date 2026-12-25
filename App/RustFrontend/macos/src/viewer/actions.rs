use super::{
    handle, open_browser,
    state::State,
    wire::{ActionsReference, Address, Check, CheckScope},
};
use crate::{
    checks::{check_row, stale},
    wire::milliseconds,
};
use gh_design_system::{Palette, column, control, label, row as controls, typography};
use gh_rust_frontend::{
    checks::{CheckEntry, CheckStatus, short_context},
    dashboard::BackendFailure,
    viewer::Section,
};
use gpui::{App, Div, prelude::*};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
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

#[derive(Clone)]
pub(super) struct Request {
    token: Uuid,
    reference: ActionsReference,
    check: String,
    name: String,
    url: String,
    target: Target,
}

pub(super) struct Selection {
    request: Request,
    result: Option<Result<CheckEntry, BackendFailure>>,
}

impl Request {
    fn for_check(state: &State, check: &Check) -> Option<Self> {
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

    pub(super) fn wire(&self) -> Value {
        json!({"read":{"_0":{"actionsFeature":{"_0":{"details":{
            "_0":{"viewer":{"_0":self.reference}},"target":self.target.wire()
        }}}}}})
    }

    fn same_occurrence(&self, other: &Self) -> bool {
        self.reference == other.reference && self.check == other.check && self.url == other.url
    }

    fn decode(&self, value: Value) -> Result<CheckEntry, BackendFailure> {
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

fn check_status(check: &Check) -> CheckStatus {
    CheckStatus::from_github(&check.status, check.conclusion.as_deref())
}

pub(super) fn row(state: &State, check: &Check, index: usize, window: u64, p: Palette) -> Div {
    let request = Request::for_check(state, check);
    let selection = request.as_ref().and_then(|request| {
        state
            .checks
            .details
            .as_ref()
            .filter(|selected| selected.request.same_occurrence(request))
    });
    let result = selection.and_then(|selected| selected.result.as_ref());
    let mut entry = match result {
        Some(Ok(detail)) => detail.clone(),
        _ => CheckEntry {
            name: check.name.clone(),
            status: check_status(check),
            started_at_ms: None,
            finished_at_ms: None,
            context: None,
            url: None,
        },
    };
    entry.url = check.details_url.clone();
    let mut body = column()
        .p_2()
        .gap_1()
        .border_b_1()
        .border_color(p.border)
        .child(check_row(("viewer-check", index), &entry, p, |url, cx| {
            open_browser(url, cx)
        }));
    if let Some(request) = request {
        let expanded = selection.is_some();
        let title = if expanded {
            "Hide Actions details"
        } else {
            "Show Actions details"
        };
        let verb = if expanded { "Hide" } else { "Show" };
        body = body.child(
            controls().child(
                control(("viewer-check-details", index), title, p, move |cx| {
                    toggle(window, request.clone(), cx)
                })
                .aria_label(format!("{verb} Actions details for {}", check.name)),
            ),
        );
    }
    match (selection, result) {
        (Some(_), None) => body.child(label(
            "Loading Actions details…",
            typography::BODY,
            p.secondary,
        )),
        (_, Some(Err(BackendFailure::StaleReference))) => body.child(stale(p)),
        (_, Some(Err(error))) => body.child(label(
            crate::failure::failure(error),
            typography::BODY,
            p.warning,
        )),
        _ => body,
    }
}

#[cfg(feature = "render-fixture")]
pub(super) fn open_fixture_job(window: u64, cx: &mut App) {
    let Some(view) = handle(window, cx) else {
        return;
    };
    let request = view
        .update(cx, |viewer, _, _| {
            viewer.state.checks.rows.rows.iter().find_map(|check| {
                let request = Request::for_check(&viewer.state, check)?;
                matches!(request.target, Target::Job { .. }).then_some(request)
            })
        })
        .ok()
        .flatten();
    if let Some(request) = request {
        toggle(window, request, cx);
    }
}

fn toggle(window: u64, mut request: Request, cx: &mut App) {
    request.token = Uuid::new_v4();
    let Some(view) = handle(window, cx) else {
        return;
    };
    let started = view
        .update(cx, |viewer, _, cx| {
            let state = &mut viewer.state;
            if state.section != Section::Checks || !current(state, &request) {
                return false;
            }
            let closing = state
                .checks
                .details
                .as_ref()
                .is_some_and(|selected| selected.request.same_occurrence(&request));
            state.checks.details = (!closing).then(|| Selection {
                request: request.clone(),
                result: None,
            });
            cx.notify();
            !closing
        })
        .unwrap_or(false);
    if started {
        super::read_actions(window, request, cx);
    }
}

fn current(state: &State, request: &Request) -> bool {
    state.checks.rows.rows.iter().any(|check| {
        check_key(check) == request.check
            && check.details_url.as_deref() == Some(request.url.as_str())
            && Request::for_check(state, check)
                .is_some_and(|current| request.same_occurrence(&current))
    })
}

pub(super) fn complete(
    window: u64,
    request: &Request,
    result: Result<Value, BackendFailure>,
    cx: &mut App,
) {
    let Some(view) = handle(window, cx) else {
        return;
    };
    let _ = view.update(cx, |viewer, _, cx| {
        let state = &mut viewer.state;
        if state.section != Section::Checks || !current(state, request) {
            return;
        }
        if let Some(selected) = state
            .checks
            .details
            .as_mut()
            .filter(|selected| selected.request.token == request.token)
        {
            selected.result = Some(result.and_then(|payload| request.decode(payload)));
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_rust_frontend::viewer::Link;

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
}
