use super::dashboard::Input;
use super::{Bridge, Command, Event, FULL, INVALID, MAX_PENDING, OK, Outgoing, STALE, Scope};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::dashboard_details::attempts::logs::{
    BoundedLogFailure, JobLogError, JobLogHttpRequest, JobLogPreview, JobLogProgress, JobLogRead,
    JobLogRequest, JobLogResponse, JobLogSelection, JobLogTruncation,
};
use gh_rust_github_core::dashboard_details::attempts::{ActionsReadError, ActionsScopes};
use gh_rust_github_core::reads::Origin;
use std::collections::VecDeque;
use std::sync::Arc;

pub(super) const INSTALL_FLAG: u64 = 256;
pub(super) const SUBMIT: u32 = 16;
pub(super) const COMPLETE: u32 = 17;
pub(super) const START: u32 = 4;
const ERROR: u32 = 22;
const SELECTION_LIMIT: usize = 256;

#[derive(Default)]
pub(super) struct Runtime {
    selections: VecDeque<Selection>,
    work: Option<Work>,
}

struct Selection {
    handle: u64,
    scope: Scope,
    generation: DashboardGeneration,
    job: JobLogSelection,
}

struct Work {
    scope: Scope,
    generation: DashboardGeneration,
    token: u64,
    log: JobLogRead,
    effect: Option<(u64, JobLogRequest)>,
}

impl Runtime {
    pub(super) fn issue(
        &mut self,
        handle: u64,
        scope: Scope,
        generation: DashboardGeneration,
        job: JobLogSelection,
    ) {
        if self.selections.len() == SELECTION_LIMIT {
            self.selections.pop_front();
        }
        self.selections.push_back(Selection {
            handle,
            scope,
            generation,
            job,
        });
    }

    pub(super) fn owns(&self, scope: Scope, token: u64) -> bool {
        self.work
            .as_ref()
            .is_some_and(|work| work.scope == scope && work.token == token)
    }
}

impl Bridge {
    pub(super) fn submit_log(&mut self, command: &Command, body: &[u8]) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        if command.code == 1 && command.token == 0 && body.is_empty() {
            self.retire_logs();
            return OK;
        }
        if command.token == 0 || command.code != 0 {
            return INVALID;
        }
        let mut input = Input(body);
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let Ok(handle) = <[u8; 8]>::try_from(input.0) else {
            return INVALID;
        };
        let handle = u64::from_be_bytes(handle);
        let Some(logs) = &self.logs else {
            return INVALID;
        };
        if logs.work.is_some()
            || self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|work| work.token == command.token)
            || self
                .details
                .as_ref()
                .is_some_and(|details| details.owns_token(command.token))
            || self
                .actions
                .as_ref()
                .is_some_and(|actions| actions.owns_token(command.token))
        {
            return FULL;
        }
        self.state.entered += 1;
        let Some(selection) = logs.selections.iter().find(|selection| {
            selection.scope == scope
                && selection.generation == generation
                && selection.handle == handle
        }) else {
            self.log_error(
                scope,
                command.token,
                JobLogError::Context(ActionsReadError::ExpiredReference),
                command,
            );
            return OK;
        };
        let viewer = crate::viewer::ActionsAuthority {
            viewers: &self.viewers,
            physical: scope,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation,
            },
            current_scope: self
                .coordinator
                .scope(gh_rust_github_core::reads::Partition::Authenticated),
        };
        let authorities = ActionsScopes {
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation,
            },
            viewer: Some(&viewer),
        };
        let api = Origin::new("https", "api.github.com", None);
        let actions = self.actions.as_ref().expect("installed Actions fixture");
        match actions.reads.start_job_log_with_api_origin(
            &self.coordinator,
            authorities,
            &selection.job,
            &api,
        ) {
            Ok(log) => {
                let request = log.next_request().expect("new log has an API effect");
                self.start_log_effect(
                    Work {
                        scope,
                        generation,
                        token: command.token,
                        log,
                        effect: None,
                    },
                    request,
                    command,
                );
            }
            Err(error) => self.log_error(scope, command.token, error, command),
        }
        OK
    }

    fn start_log_effect(&mut self, mut work: Work, request: JobLogRequest, command: &Command) {
        let viewer = crate::viewer::ActionsAuthority {
            viewers: &self.viewers,
            physical: work.scope,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: work.generation,
            },
            current_scope: self
                .coordinator
                .scope(gh_rust_github_core::reads::Partition::Authenticated),
        };
        let authorities = ActionsScopes {
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: work.generation,
            },
            viewer: Some(&viewer),
        };
        if let Err(error) = work
            .log
            .admit_request(&request, &self.coordinator, authorities)
        {
            return self.log_error(work.scope, work.token, error, command);
        }
        let (code, payload) = match request.request() {
            JobLogHttpRequest::Api {
                origin,
                target,
                lease,
            } if *origin == Origin::new("https", "api.github.com", None)
                && *lease == work.scope.credential().lease =>
            {
                (0, target.as_bytes())
            }
            JobLogHttpRequest::Api { .. } => {
                return self.log_error(work.scope, work.token, JobLogError::Unavailable, command);
            }
            JobLogHttpRequest::Storage { signed_url } => (1, signed_url.as_bytes()),
        };
        let mut wire = self.wire.borrow_mut();
        wire.token = wire
            .token
            .checked_add(1)
            .expect("attempt identity exhausted");
        let attempt = wire.token;
        wire.events.push_back(Outgoing(
            Event {
                scope: work.scope,
                token: attempt,
                tag: START,
                code,
                value: request.maximum_decoded_bytes() as u64,
                count: payload.len() as u32,
            },
            Arc::from(payload),
        ));
        work.effect = Some((attempt, request));
        self.logs.as_mut().unwrap().work = Some(work);
    }

    pub(super) fn complete_log(&mut self, command: &Command, headers: &[u8], body: &[u8]) -> u32 {
        let Some(logs) = &mut self.logs else {
            return INVALID;
        };
        if self.wire.borrow().scope != Some(command.scope)
            || !logs.work.as_ref().is_some_and(|work| {
                work.scope == command.scope
                    && work
                        .effect
                        .as_ref()
                        .is_some_and(|(attempt, _)| *attempt == command.token)
            })
        {
            return STALE;
        }
        let (_, request) = logs.work.as_ref().unwrap().effect.as_ref().unwrap();
        if body.len() > request.maximum_decoded_bytes() {
            return INVALID;
        }
        let Some(response) = response(command.code, headers, body) else {
            return INVALID;
        };
        let mut work = logs.work.take().unwrap();
        let (_, request) = work.effect.take().unwrap();
        let viewer = crate::viewer::ActionsAuthority {
            viewers: &self.viewers,
            physical: work.scope,
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: work.generation,
            },
            current_scope: self
                .coordinator
                .scope(gh_rust_github_core::reads::Partition::Authenticated),
        };
        let authorities = ActionsScopes {
            dashboard: DashboardScope {
                catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                generation: work.generation,
            },
            viewer: Some(&viewer),
        };
        match work
            .log
            .complete_bounded(&request, response, &self.coordinator, authorities)
        {
            Some(JobLogProgress::BoundedRequest(next)) => {
                self.start_log_effect(work, next, command)
            }
            Some(JobLogProgress::Finished(Ok(preview))) => {
                self.emit_terminal(work.scope, work.token, 0, 0, encode_preview(preview));
            }
            Some(JobLogProgress::Finished(Err(error))) => {
                self.log_error(work.scope, work.token, error, command)
            }
            None => self.log_error(work.scope, work.token, JobLogError::Cancelled, command),
        }
        OK
    }

    pub(super) fn cancel_log(&mut self) -> u32 {
        let Some(mut work) = self.logs.as_mut().and_then(|logs| logs.work.take()) else {
            return STALE;
        };
        if work.log.cancel().is_some() {
            if let Some((token, _)) = work.effect {
                self.wire.borrow_mut().events.push_back(Outgoing(
                    Event {
                        scope: work.scope,
                        token,
                        tag: 2,
                        ..Event::default()
                    },
                    Arc::from([]),
                ));
            }
        }
        self.emit_terminal(work.scope, work.token, 1, 0, Arc::from([]));
        OK
    }

    pub(super) fn retire_logs(&mut self) {
        if let Some(logs) = &mut self.logs {
            logs.selections.clear();
            self.cancel_log();
        }
    }

    fn log_error(&mut self, scope: Scope, token: u64, error: JobLogError, command: &Command) {
        let code = match error {
            JobLogError::AccessDenied => 0,
            JobLogError::Expired => 1,
            JobLogError::RedirectRejected => 2,
            JobLogError::Unavailable => 3,
            JobLogError::RequestFailed => 4,
            JobLogError::Cancelled => return self.emit_terminal(scope, token, 1, 0, Arc::from([])),
            JobLogError::Context(error) => {
                return self.actions_error(scope, token, error, command, false);
            }
        };
        self.emit_terminal(scope, token, ERROR, code, Arc::from([]));
    }
}

fn response<'a>(
    code: u32,
    headers: &'a [u8],
    body: &'a [u8],
) -> Option<Result<JobLogResponse<'a>, BoundedLogFailure>> {
    match code {
        0 if headers.is_empty() && body.is_empty() => Some(Err(BoundedLogFailure::Failed)),
        1 if headers.is_empty() && body.is_empty() => Some(Err(BoundedLogFailure::Cancelled)),
        2 if headers.is_empty() && body.is_empty() => Some(Err(BoundedLogFailure::RejectedRoute)),
        200..=599 if body.len() <= 64 * 1024 => {
            let mut input = Input(headers);
            let truncated = match input.byte()? {
                0 => false,
                1 => true,
                _ => return None,
            };
            let location = optional_text(&mut input)?;
            let mime_type = optional_text(&mut input)?;
            if !input.0.is_empty() {
                return None;
            }
            Some(Ok(JobLogResponse {
                status: code as u16,
                location,
                mime_type,
                bytes: body,
                truncated,
            }))
        }
        _ => None,
    }
}

fn optional_text<'a>(input: &mut Input<'a>) -> Option<Option<&'a str>> {
    match input.byte()? {
        0 => Some(None),
        1 => input.text().map(Some),
        _ => None,
    }
}

fn encode_preview(preview: JobLogPreview) -> Arc<[u8]> {
    let code = match preview.truncation {
        None => 0,
        Some(JobLogTruncation::Beginning) => 1,
        Some(JobLogTruncation::End) => 2,
    };
    let mut bytes = vec![code];
    bytes.extend(preview.text.into_bytes());
    bytes.into()
}
