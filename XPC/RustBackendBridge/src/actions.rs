use super::dashboard::{Input, optional_text, text};
use super::settings::{Callbacks, Platform};
use super::{Bridge, Command, FULL, INVALID, MAX_PENDING, Mode, OK, STALE, Scope};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::attempts::{
    ActionsOrigin, ActionsRead, ActionsReadError, ActionsReadId, ActionsReadResult, ActionsReads,
    ActionsScopes, ActionsTarget,
};
use gh_rust_github_core::dashboard_details::{
    DashboardScope, DetailEndpoints, DetailError, DetailFields, DetailUrlParts,
};
use gh_rust_github_core::reads::{Completion, Origin, ReadError};
use gh_rust_github_core::settings_catalog::response::FieldConversions;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(super) const SUBMIT: u32 = 15;
const VIEWER_TARGET_OFFSET: u32 = 3;
const UNSUPPORTED: u32 = 18;
const HTTP_STATUS: u32 = 19;
const CHANGED_HEAD: u32 = 20;

pub(super) struct Runtime {
    pub(super) reads: ActionsReads,
    work: Option<Work>,
}

struct Work {
    id: ActionsReadId,
    generation: DashboardGeneration,
    scope: Scope,
    token: u64,
    viewer: bool,
}

impl Runtime {
    pub(super) fn new(origin: Origin) -> Self {
        Self {
            reads: ActionsReads::new(DetailEndpoints {
                rest_origin: origin.clone(),
                rest_base_path: String::new(),
                graphql_origin: origin,
                graphql_target: "/graphql".into(),
                maximum_response_bytes: super::MAX_BODY,
                maximum_job_pages: 1,
            }),
            work: None,
        }
    }

    pub(super) fn owns(&self, scope: Scope, token: u64) -> bool {
        self.work
            .as_ref()
            .is_some_and(|work| work.scope == scope && work.token == token)
    }

    pub(super) fn is_active_on(&self, scope: Scope) -> bool {
        self.work.as_ref().is_some_and(|work| work.scope == scope)
    }

    pub(super) fn owns_token(&self, token: u64) -> bool {
        self.work.as_ref().is_some_and(|work| work.token == token)
    }

    pub(super) fn uses_viewer(&self) -> bool {
        self.work.as_ref().is_some_and(|work| work.viewer)
    }
}

impl Bridge {
    pub(super) fn submit_actions(&mut self, command: &Command, bytes: &[u8]) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) || command.token == 0 {
            return STALE;
        }
        let Some(actions) = &mut self.actions else {
            return INVALID;
        };
        if actions.work.is_some()
            || self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|work| work.token == command.token)
            || self
                .details
                .as_ref()
                .is_some_and(|details| details.owns_token(command.token))
        {
            return FULL;
        }
        let mut input = Input(bytes);
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let viewer_origin = self.mode == Some(Mode::ViewerActions)
            || self.mode == Some(Mode::Integrated) && command.code >= VIEWER_TARGET_OFFSET;
        let target_code = if self.mode == Some(Mode::Integrated) && viewer_origin {
            command.code - VIEWER_TARGET_OFFSET
        } else {
            command.code
        };
        let origin = if viewer_origin {
            input.viewer_reference().map(ActionsOrigin::Viewer)
        } else {
            input.reference().map(ActionsOrigin::Dashboard)
        };
        let Some(origin) = origin else { return INVALID };
        let target = match target_code {
            0 => input.id().map(ActionsTarget::Run),
            1 => input.id().map(|id| ActionsTarget::Job { id, run_id: None }),
            2 => input
                .id()
                .zip(input.id())
                .map(|(id, run_id)| ActionsTarget::Job {
                    id,
                    run_id: Some(run_id),
                }),
            _ => None,
        };
        let Some(target) = target.filter(|_| input.0.is_empty()) else {
            return INVALID;
        };
        let address = origin.address();
        if self.origin.scheme() != "https"
            && (address.owner != "fixture"
                || address.repository != "project"
                || address.number != 1)
        {
            return INVALID;
        }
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
        self.state.entered += 1;
        match actions.reads.start(
            &mut self.coordinator,
            authorities,
            origin,
            ActionsRead::Details(target),
        ) {
            Ok(id) => {
                actions.work = Some(Work {
                    id,
                    generation,
                    scope,
                    token: command.token,
                    viewer: viewer_origin,
                })
            }
            Err(error) => self.actions_error(scope, command.token, error, command, false),
        }
        OK
    }

    pub(super) fn cancel_actions(&mut self) -> u32 {
        let actions = self.actions.as_mut().expect("installed Actions fixture");
        let work = actions.work.take().expect("admitted Actions read");
        actions.reads.cancel(&mut self.coordinator, work.id);
        self.emit_terminal(work.scope, work.token, 1, 0, Arc::from([]));
        OK
    }

    pub(super) fn finish_actions(
        &mut self,
        completion: &Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let Some(actions) = &mut self.actions else {
            return;
        };
        let Some(work) = &actions.work else { return };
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
        let platform = callbacks.operation(work.token);
        let Some(terminal) =
            actions
                .reads
                .complete(&mut self.coordinator, authorities, completion, &platform)
        else {
            return;
        };
        let work = actions.work.take().unwrap();
        debug_assert_eq!(terminal.id, work.id);
        let job_log = terminal.job_log_selection().cloned();
        let now = UNIX_EPOCH + Duration::from_millis(command.unix_ms);
        let encoded = terminal
            .result
            .as_ref()
            .ok()
            .and_then(|result| encode(result, now));
        if encoded.is_some() {
            if let Some(writes) = &mut self.actions_writes {
                writes.issue_selection(work.scope, work.token, work.generation, &terminal, now);
            }
        }
        match terminal.result {
            Ok(_) => {
                let (code, payload) = match encoded {
                    Some(bytes) => (0, bytes.into()),
                    None => (4, Arc::from([])),
                };
                let mut selection = 0;
                if code == 0 {
                    if let (Some(logs), Some(job)) = (&mut self.logs, job_log) {
                        logs.issue(work.token, work.scope, work.generation, job);
                        selection = work.token;
                    }
                }
                self.emit_terminal(work.scope, work.token, code, selection, payload);
            }
            Err(error) => self.actions_error(work.scope, work.token, error, command, overflow),
        }
    }

    pub(super) fn actions_error(
        &mut self,
        scope: Scope,
        token: u64,
        error: ActionsReadError,
        command: &Command,
        overflow: bool,
    ) {
        use ActionsReadError as Error;
        let (code, value) = match error {
            Error::StaleGeneration | Error::ExpiredReference => (10, 0),
            Error::StaleReference => (9, 0),
            Error::ChangedSession => (1, 0),
            Error::PermissionDenied => (7, 0),
            Error::ResourceUnavailable(status) => (HTTP_STATUS, u64::from(status)),
            Error::UnsupportedCheck => (UNSUPPORTED, 0),
            Error::Detail(DetailError::ChangedHead) => (CHANGED_HEAD, 0),
            Error::Detail(DetailError::Read(ReadError::HttpStatus(status))) if status != 401 => {
                (HTTP_STATUS, u64::from(status))
            }
            Error::Detail(DetailError::Read(error)) => {
                return self.terminal(scope, token, Err(error), command, overflow);
            }
            _ => (2, 0),
        };
        self.emit_terminal(scope, token, code, value, Arc::from([]));
    }
}

fn encode(result: &ActionsReadResult, now: SystemTime) -> Option<Vec<u8>> {
    let ActionsReadResult::Details {
        run,
        job,
        viewer_can_retry,
    } = result
    else {
        return None;
    };
    let mut bytes = vec![
        u8::from(*viewer_can_retry),
        u8::from(run.retry_limit_reached(now)),
    ];
    bytes.extend(run.id.to_be_bytes());
    bytes.extend(run.attempt.to_be_bytes());
    text(&mut bytes, &run.status)?;
    optional_text(&mut bytes, run.conclusion.as_deref())?;
    optional_text(&mut bytes, run.url.as_deref())?;
    bytes.push(u8::from(job.is_some()));
    if let Some(job) = job {
        bytes.extend(job.id.to_be_bytes());
        bytes.push(u8::from(job.attempt.is_some()));
        if let Some(attempt) = job.attempt {
            bytes.extend(attempt.to_be_bytes());
        }
        text(&mut bytes, &job.status)?;
        optional_text(&mut bytes, job.conclusion.as_deref())?;
        optional_text(&mut bytes, job.url.as_deref())?;
    }
    if let Some(job) = job {
        optional_text(&mut bytes, job.name.as_deref())?;
        super::dashboard_details::date(&mut bytes, job.started_at)?;
        super::dashboard_details::date(&mut bytes, job.completed_at)?;
        optional_text(&mut bytes, job.failed_step.as_deref())?;
    }
    Some(bytes)
}

impl DetailFields for Platform {
    fn url(&self, value: &str) -> Option<String> {
        FieldConversions::url(self, value)
    }

    fn date(&self, value: &str) -> Option<SystemTime> {
        FieldConversions::date(self, value)
    }

    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        // Direct diagnostics start with a verified target ID, with no check URL routing.
        None
    }
}
