use super::super::dashboard::Input;
use super::super::settings::Callbacks;
use super::super::{
    Bridge, Command, INVALID, MAX_LARGE_BODY, OK, Pending, PendingWork, STALE, Scope,
};
use gh_rust_github_core::dashboard::DashboardGeneration;
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::reads::Completion;
use gh_rust_github_core::settings_catalog::response::FieldConversions;
use gh_rust_github_core::viewer::ViewerEndpoints;
use std::sync::Arc;

pub(crate) struct ChecksWork {
    pub(crate) binding: u64,
    generation: DashboardGeneration,
}

impl Bridge {
    pub(super) fn submit_checks(
        &mut self,
        command: &Command,
        binding: u64,
        generation: DashboardGeneration,
        mut input: Input<'_>,
    ) -> u32 {
        let cursor = match input.byte() {
            Some(0) => None,
            Some(1) => match input.text() {
                Some(cursor) => Some(cursor),
                None => return INVALID,
            },
            _ => return INVALID,
        };
        if !input.0.is_empty() {
            return INVALID;
        }
        let scope = command.scope;
        let Some(bound) = self
            .viewers
            .get_mut(&binding)
            .filter(|bound| bound.scope == scope)
        else {
            return STALE;
        };
        self.state.entered += 1;
        let dashboard = DashboardScope {
            generation,
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
        };
        if let Err(error) = bound.reads.validate_origin(dashboard, &self.coordinator) {
            self.viewer_error(command, scope, command.token, error.into(), false, true);
            return OK;
        }
        let origin = self.origin.clone();
        let endpoints = ViewerEndpoints {
            rest_origin: origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: origin,
            graphql_target: "/graphql".into(),
        };
        match bound
            .reads
            .subscribe_checks(cursor, generation, &endpoints, &mut self.coordinator)
        {
            Ok(subscription) => self.pending.push(Pending {
                subscription,
                scope,
                token: command.token,
                work: PendingWork::Checks(ChecksWork {
                    binding,
                    generation,
                }),
            }),
            Err(error) => self.viewer_error(command, scope, command.token, error, false, true),
        }
        OK
    }

    pub(crate) fn finish_checks(
        &mut self,
        scope: Scope,
        token: u64,
        work: ChecksWork,
        completion: Completion,
        command: &Command,
        overflow: bool,
        callbacks: Callbacks,
    ) {
        let Some(bound) = self
            .viewers
            .get_mut(&work.binding)
            .filter(|bound| bound.scope == scope)
        else {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        };
        let dashboard = DashboardScope {
            generation: work.generation,
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
        };
        if let Err(error) = bound.reads.validate_origin(dashboard, &self.coordinator) {
            bound
                .reads
                .cancel_checks(completion.subscription, &mut self.coordinator);
            return self.viewer_error(command, scope, token, error.into(), false, true);
        }
        let raw = completion.result.as_ref().ok().cloned();
        if raw
            .as_ref()
            .is_some_and(|bytes| bytes.len() > MAX_LARGE_BODY)
        {
            bound
                .reads
                .cancel_checks(completion.subscription, &mut self.coordinator);
            return self.emit_terminal(scope, token, 4, 0, Arc::from([]));
        }
        let platform = callbacks.operation(token);
        match bound
            .reads
            .complete_checks(completion, work.generation, &self.coordinator, |url| {
                platform.url(url)
            }) {
            Ok(page) => {
                let raw = raw.expect("validated Checks payload");
                let mut payload = Vec::with_capacity(raw.len() + 17);
                payload.push(u8::from(page.actions_reference.is_some()));
                if let Some(reference) = page.actions_reference {
                    payload.extend(reference.id.to_be_bytes());
                }
                payload.extend_from_slice(&raw);
                self.emit_terminal(scope, token, 0, 0, payload.into());
            }
            Err(error) => self.viewer_error(command, scope, token, error, overflow, true),
        }
    }
}
