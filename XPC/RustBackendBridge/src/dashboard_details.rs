use super::dashboard::{Input, optional_text, text};
use super::settings::{self, Callbacks, Platform};
use super::{Bridge, Command, FULL, INVALID, MAX_LARGE_BODY, MAX_PENDING, OK, STALE, Scope};
use gh_rust_github_core::dashboard::{CatalogError, Check, DashboardGeneration};
use gh_rust_github_core::dashboard_details::{
    DashboardDetails, DashboardScope, DetailEndpoints, DetailError, DetailFields, DetailId,
    DetailRead, DetailResult, DetailTerminal, DetailUrlParts, WorkflowJobsError,
};
use gh_rust_github_core::reads::{Completion, Origin, ReadError};
use gh_rust_github_core::settings_catalog::response::FieldConversions;
use std::sync::Arc;
use std::time::SystemTime;

pub(super) const INSTALL_FLAG: u64 = 512;
pub(super) const SUBMIT: u32 = 18;
pub(super) const MAX_ATTEMPTS: usize = 16;
const FAILURE: u32 = 23;

pub(super) struct Runtime {
    reads: DashboardDetails,
    work: Option<Work>,
}

struct Work {
    id: DetailId,
    generation: DashboardGeneration,
    scope: Scope,
    token: u64,
}

impl Runtime {
    pub(super) fn new(origin: Origin, maximum_job_pages: usize) -> Self {
        Self {
            reads: DashboardDetails::new(DetailEndpoints {
                rest_origin: origin.clone(),
                rest_base_path: String::new(),
                graphql_origin: origin,
                graphql_target: "/graphql".into(),
                maximum_response_bytes: MAX_LARGE_BODY,
                maximum_job_pages,
            }),
            work: None,
        }
    }

    pub(super) fn owns(&self, scope: Scope, token: u64) -> bool {
        self.work
            .as_ref()
            .is_some_and(|work| work.scope == scope && work.token == token)
    }

    pub(super) fn owns_token(&self, token: u64) -> bool {
        self.work.as_ref().is_some_and(|work| work.token == token)
    }
}

impl Bridge {
    pub(super) fn submit_dashboard_detail(&mut self, command: &Command, bytes: &[u8]) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        if command.token == 0 {
            return INVALID;
        }
        let Some(details) = &mut self.details else {
            return INVALID;
        };
        if details.work.is_some()
            || self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|work| work.token == command.token)
            || self
                .actions
                .as_ref()
                .is_some_and(|actions| actions.owns_token(command.token))
            || self
                .logs
                .as_ref()
                .is_some_and(|logs| logs.owns(scope, command.token))
        {
            return FULL;
        }

        let mut input = Input(bytes);
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let Some(reference) = input.reference() else {
            return INVALID;
        };
        let Some(read) = decode_read(command.code, input) else {
            return INVALID;
        };
        let address = (
            &*reference.address.owner,
            &*reference.address.repository,
            reference.address.number,
        );
        let probe_row =
            self.mode == Some(crate::Mode::Integrated) && address == ("fixture", "project", 1);
        if self.origin.scheme() != "https" && !probe_row && address != ("elsewhere", "library", 2) {
            return INVALID;
        }
        self.state.entered += 1;
        let dashboard = DashboardScope {
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
        };
        match details
            .reads
            .start(&mut self.coordinator, dashboard, Some(&reference), read)
        {
            Ok(id) => {
                details.work = Some(Work {
                    id,
                    generation,
                    scope,
                    token: command.token,
                })
            }
            Err(error) => self.detail_error(scope, command.token, error, command, false),
        }
        OK
    }

    pub(super) fn finish_dashboard_detail(
        &mut self,
        completion: &Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let Some(details) = &mut self.details else {
            return;
        };
        let Some(work) = &details.work else { return };
        let dashboard = DashboardScope {
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation: work.generation,
        };
        let fields = Fields(callbacks.operation(work.token));
        let Some(terminal) =
            details
                .reads
                .complete(&mut self.coordinator, dashboard, completion, &fields)
        else {
            return;
        };
        let work = details.work.take().unwrap();
        self.finish_detail_terminal(work, terminal, command, overflow);
    }

    pub(super) fn cancel_dashboard_detail(&mut self, command: &Command) -> u32 {
        let Some(details) = &mut self.details else {
            return STALE;
        };
        let Some(work) = details.work.take() else {
            return STALE;
        };
        let Some(terminal) = details.reads.cancel(&mut self.coordinator, work.id) else {
            return STALE;
        };
        self.finish_detail_terminal(work, terminal, command, false);
        OK
    }

    fn finish_detail_terminal(
        &mut self,
        work: Work,
        terminal: DetailTerminal,
        command: &Command,
        overflow: bool,
    ) {
        debug_assert_eq!(terminal.id, work.id);
        match terminal.result {
            Ok(result) => match encode(result) {
                Some(bytes) => self.emit_terminal(work.scope, work.token, 0, 0, bytes.into()),
                None => self.emit_terminal(work.scope, work.token, 4, 0, Arc::from([])),
            },
            Err(error) => self.detail_error(work.scope, work.token, error, command, overflow),
        }
    }

    fn detail_error(
        &mut self,
        scope: Scope,
        token: u64,
        error: DetailError,
        command: &Command,
        overflow: bool,
    ) {
        let (code, value, payload): (u32, u64, Arc<[u8]>) = match error {
            DetailError::ChangedHead => (FAILURE, 0, Arc::from([])),
            DetailError::MissingHead => (FAILURE, 1, Arc::from([])),
            DetailError::ChangedSession => (FAILURE, 2, Arc::from([])),
            DetailError::Unauthenticated => (3, 0, Arc::from([])),
            DetailError::Reference(CatalogError::ExpiredReference) => (10, 0, Arc::from([])),
            DetailError::Reference(_) => (9, 0, Arc::from([])),
            DetailError::Read(ReadError::HttpStatus(status)) if status != 401 => {
                (FAILURE, 3, Arc::from(status.to_be_bytes()))
            }
            DetailError::Read(error) => {
                return self.terminal(scope, token, Err(error), command, overflow);
            }
            DetailError::WorkflowJobs { run_id, error } => {
                let status = match error {
                    WorkflowJobsError::Read(
                        error @ (ReadError::HttpStatus(401) | ReadError::RateLimited(_)),
                    ) => {
                        return self.terminal(scope, token, Err(error), command, overflow);
                    }
                    WorkflowJobsError::Read(ReadError::HttpStatus(status)) => status,
                    _ => 0,
                };
                let mut payload = run_id.to_be_bytes().to_vec();
                payload.extend(status.to_be_bytes());
                (FAILURE, 4, payload.into())
            }
            _ => (2, 0, Arc::from([])),
        };
        self.emit_terminal(scope, token, code, value, payload);
    }
}

fn decode_read(code: u32, mut input: Input<'_>) -> Option<DetailRead> {
    let first = input.byte()?;
    let second = input.byte().filter(|value| (1..=100).contains(value))?;
    if !input.0.is_empty() {
        return None;
    }
    match code {
        0 => Some(DetailRead::Checks {
            verdict: match first {
                0 => Check::None,
                1 => Check::Unavailable,
                2 => Check::Pending,
                3 => Check::Passing,
                4 => Check::Failing,
                _ => return None,
            },
            context_limit: i64::from(second),
        }),
        1 if (1..=100).contains(&first) => Some(DetailRead::ReviewComments {
            thread_limit: i64::from(first),
            comment_limit: i64::from(second),
        }),
        _ => None,
    }
}

struct Fields(Platform);

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        FieldConversions::url(&self.0, value)
    }

    fn date(&self, value: &str) -> Option<SystemTime> {
        FieldConversions::date(&self.0, value)
    }

    fn url_parts(&self, value: &str) -> Option<DetailUrlParts> {
        self.0.dashboard_url_parts(value)
    }
}

fn encode(result: DetailResult) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    match result {
        DetailResult::Checks(details) => {
            count(&mut bytes, details.workflow_runs.len())?;
            for run in details.workflow_runs {
                bytes.extend(run.id.to_be_bytes());
                text(&mut bytes, &run.name)?;
                text(&mut bytes, &run.status)?;
                optional_text(&mut bytes, run.conclusion.as_deref())?;
                optional_text(&mut bytes, run.details_url.as_deref())?;
                count(&mut bytes, run.jobs.len())?;
                for job in run.jobs {
                    bytes.extend(job.id.to_be_bytes());
                    text(&mut bytes, &job.name)?;
                    text(&mut bytes, &job.status)?;
                    optional_text(&mut bytes, job.conclusion.as_deref())?;
                    date(&mut bytes, job.created_at)?;
                    date(&mut bytes, job.started_at)?;
                    date(&mut bytes, job.completed_at)?;
                    optional_text(&mut bytes, job.details_url.as_deref())?;
                    count(&mut bytes, job.steps.len())?;
                    for step in job.steps {
                        bytes.extend(step.number.to_be_bytes());
                        text(&mut bytes, &step.name)?;
                        text(&mut bytes, &step.status)?;
                        optional_text(&mut bytes, step.conclusion.as_deref())?;
                        date(&mut bytes, step.started_at)?;
                        date(&mut bytes, step.completed_at)?;
                        optional_text(&mut bytes, step.details_url.as_deref())?;
                    }
                }
            }
            count(&mut bytes, details.external_checks.len())?;
            for check in details.external_checks {
                text(&mut bytes, &check.name)?;
                text(&mut bytes, &check.status)?;
                optional_text(&mut bytes, check.conclusion.as_deref())?;
                optional_text(&mut bytes, check.details_url.as_deref())?;
                optional_text(&mut bytes, check.summary.as_deref())?;
                bytes.push(u8::from(check.actions_target.is_some()));
                if let Some(target) = check.actions_target {
                    bytes.extend(target.job_id.to_be_bytes());
                    bytes.push(u8::from(target.run_id.is_some()));
                    if let Some(run_id) = target.run_id {
                        bytes.extend(run_id.to_be_bytes());
                    }
                }
            }
            bytes.push(u8::from(details.is_complete));
        }
        DetailResult::ReviewComments {
            thread_count,
            comments,
        } => {
            count(&mut bytes, thread_count)?;
            count(&mut bytes, comments.len())?;
            for comment in comments {
                text(&mut bytes, &comment.url)?;
                text(&mut bytes, &comment.author_login)?;
                text(&mut bytes, &comment.body)?;
                text(&mut bytes, &comment.file)?;
                optional_text(&mut bytes, comment.author_avatar_url.as_deref())?;
                date(&mut bytes, comment.created_at)?;
            }
        }
    }
    (bytes.len() <= MAX_LARGE_BODY).then_some(bytes)
}

fn count(bytes: &mut Vec<u8>, value: usize) -> Option<()> {
    bytes.extend(u32::try_from(value).ok()?.to_be_bytes());
    Some(())
}

pub(super) fn date(bytes: &mut Vec<u8>, value: Option<SystemTime>) -> Option<()> {
    bytes.push(u8::from(value.is_some()));
    if let Some(value) = value {
        bytes.extend(settings::dashboard_time_bytes(value)?);
    }
    Some(())
}
