use crate::scheduler::Driver;
use crate::{
    Bridge, Command, INVALID, Id, OK, STALE, Scope, Timeline, WireTransport,
    scheduler_codec as codec, settings,
};
use gh_rust_github_core::notifications::reader::{Endpoints, ResponseFields};
use gh_rust_github_core::notifications::replay::Cursor;
use gh_rust_github_core::reads::{Completion, Origin, ReadCoordinator};
use gh_rust_github_core::scheduling::Operation;
use gh_rust_github_core::settings_catalog::response::FieldConversions;
use std::collections::VecDeque;
use std::sync::Arc;

const HISTORY_LIMIT: usize = 64;

pub(super) struct Runtime {
    pub(super) driver: Driver<Timeline>,
    manual: Option<(Operation, Scope, u64)>,
    occurrence_times: VecDeque<(Cursor, u64)>,
}

struct Fields(settings::Platform);

impl ResponseFields for Fields {
    fn url(&self, raw: &str) -> Option<String> {
        self.0.url(raw)
    }
    fn is_date(&self, raw: &str) -> bool {
        self.0.date(raw).is_some()
    }
    fn canonical_name(&self, raw: &str) -> String {
        self.0.scheduler_name(raw)
    }
}

impl Runtime {
    pub(super) fn new(incarnation: Id, clock: Timeline, origin: Origin) -> Self {
        let endpoints = Endpoints {
            graphql_origin: origin.clone(),
            graphql_target: "/graphql".into(),
            rest_origin: origin,
            rest_base_path: String::new(),
            maximum_response_bytes: crate::MAX_BODY,
            maximum_pages_per_connection: 4,
            maximum_runs_per_repository: 20,
        };
        Self {
            driver: Driver::new(incarnation.number(), clock, endpoints),
            manual: None,
            occurrence_times: VecDeque::new(),
        }
    }

    pub(super) fn complete(
        &mut self,
        completion: &Completion,
        callbacks: settings::Callbacks,
        unix_ms: u64,
        reads: &mut ReadCoordinator<Timeline, WireTransport>,
    ) {
        let before = self.driver.notification_cursor();
        self.driver
            .complete(completion, &Fields(callbacks.operation(0)), reads);
        if let Some(after) = self.driver.notification_cursor() {
            let previous = before
                .filter(|cursor| cursor.scope == after.scope)
                .map_or(0, |cursor| cursor.revision);
            let first = previous.max(after.revision.saturating_sub(HISTORY_LIMIT as u64));
            if first < after.revision {
                self.occurrence_times
                    .retain(|(cursor, _)| cursor.scope == after.scope);
                for revision in first + 1..=after.revision {
                    self.occurrence_times
                        .push_back((Cursor { revision, ..after }, unix_ms));
                }
                while self.occurrence_times.len() > HISTORY_LIMIT {
                    self.occurrence_times.pop_front();
                }
            }
        }
    }
}

impl Bridge {
    pub(super) fn scheduler_command(
        &mut self,
        command: &Command,
        body: &[u8],
        callbacks: settings::Callbacks,
    ) -> u32 {
        if self.wire.borrow().scope != Some(command.scope) {
            return STALE;
        }
        let peer = command.scope.credential();
        let runtime = self
            .scheduler
            .as_mut()
            .expect("Scheduler mode owns its runtime");
        let bytes = match command.code {
            codec::CONFIGURE => {
                let Some(configuration) = codec::configuration(peer.session, body) else {
                    return INVALID;
                };
                if runtime
                    .driver
                    .configure(peer, configuration, &mut self.coordinator)
                    .is_err()
                {
                    return STALE;
                }
                Vec::new()
            }
            codec::REFRESH => {
                let Some((generation, after_mutation)) = codec::refresh(peer.session, body) else {
                    return INVALID;
                };
                if runtime.driver.dashboard_checkpoint().generation != Some(generation) {
                    return STALE;
                }
                if let Some(operation) = runtime.driver.refresh_dashboard(
                    peer,
                    generation,
                    after_mutation,
                    &mut self.coordinator,
                ) {
                    if runtime.driver.pending(operation) {
                        runtime.manual = Some((operation, command.scope, command.token));
                        return OK;
                    }
                }
                Vec::new()
            }
            codec::DASHBOARD => {
                let Some(after) = codec::after(body) else {
                    return INVALID;
                };
                let checkpoint = runtime.driver.dashboard_checkpoint();
                if checkpoint.generation.is_none() {
                    return STALE;
                }
                let Some(bytes) = codec::dashboard(checkpoint, after) else {
                    return INVALID;
                };
                bytes
            }
            codec::NOTIFICATIONS => {
                let Some(after) = codec::after(body) else {
                    return INVALID;
                };
                let Some(checkpoint) = runtime.driver.notification_cursor() else {
                    return STALE;
                };
                let Some(delivery) = runtime.driver.notification_delivery(peer, after) else {
                    return STALE;
                };
                let Some(bytes) = codec::notifications(checkpoint, delivery, |cursor| {
                    runtime
                        .occurrence_times
                        .iter()
                        .find(|(occurrence, _)| *occurrence == cursor)
                        .map(|(_, time)| *time)
                }) else {
                    return INVALID;
                };
                bytes
            }
            codec::CLOCK if body.is_empty() => {
                runtime.driver.wake(&mut self.coordinator);
                let completions = self.coordinator.wake_retries();
                self.finish(completions, command, false, Some(callbacks));
                Vec::new()
            }
            _ => return INVALID,
        };
        self.finish_scheduler_manual();
        self.emit_terminal(command.scope, command.token, 0, 0, bytes.into());
        OK
    }

    pub(super) fn cancel_scheduler_manual(&mut self, command: &Command) -> u32 {
        let runtime = self
            .scheduler
            .as_mut()
            .expect("Scheduler mode owns its runtime");
        let Some((operation, scope, token)) = runtime.manual else {
            return STALE;
        };
        if scope != command.scope || token != command.token {
            return STALE;
        }
        runtime.manual = None;
        runtime
            .driver
            .cancel_dashboard(operation, &mut self.coordinator);
        self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        OK
    }

    pub(super) fn finish_scheduler_manual(&mut self) {
        let Some(runtime) = &mut self.scheduler else {
            return;
        };
        let Some((operation, scope, token)) = runtime.manual else {
            return;
        };
        let disconnected = self.wire.borrow().scope != Some(scope);
        if !disconnected && runtime.driver.pending(operation) {
            return;
        }
        runtime.manual = None;
        self.emit_terminal(scope, token, u32::from(disconnected), 0, Arc::from([]));
    }
}
