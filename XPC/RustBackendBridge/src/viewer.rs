use super::dashboard::Input;
use super::settings::Callbacks;
use super::{
    Bridge, Command, FULL, INVALID, MAX_PENDING, Mode, OK, Pending, PendingWork, STALE, Scope,
};
use gh_rust_github_core::dashboard::{CatalogError, DashboardAddress, DashboardGeneration};
use gh_rust_github_core::dashboard_details::{
    DashboardScope,
    attempts::{ViewerActionsAuthority, ViewerActionsOrigin, ViewerActionsRevision},
};
use gh_rust_github_core::reads::{Completion, LimitKind, ReadError, ReadScope};
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerError, ViewerFilesEndpoints, ViewerFilesError, ViewerFilesSubscription,
    ViewerRead, ViewerReads, ViewerRequest, ViewerScope,
};
use std::sync::Arc;

const BIND: u32 = 0;
const CATALOG: u32 = 1;
const PATCH: u32 = 2;
const CLEAR: u32 = 3;
const CHECKS: u32 = 4;
const BIND_ADDRESS: u32 = 13;
const MAX_VIEWERS: usize = 32;
pub(super) const FRESH_READS_INSTALL_FLAG: u64 = 1024;

mod checks;
mod conversation;
pub(super) use checks::ChecksWork;
pub(super) use conversation::ConversationWork;

pub(super) struct Bound {
    pub scope: Scope,
    pub(super) id: u64,
    pub(super) generation: DashboardGeneration,
    pub(super) reads: ViewerReads,
    pub(super) line_attempts: super::viewer_writes::LineAttempts,
}

pub(super) struct ActionsAuthority<'a> {
    pub viewers: &'a std::collections::BTreeMap<u64, Bound>,
    pub physical: Scope,
    pub dashboard: DashboardScope<'a>,
    pub current_scope: Option<ReadScope>,
}

impl ViewerActionsAuthority for ActionsAuthority<'_> {
    fn resolve(&self, origin: &ViewerActionsOrigin) -> Option<ViewerActionsRevision> {
        self.viewers
            .values()
            .filter(|bound| bound.scope == self.physical)
            .find_map(|bound| {
                bound
                    .reads
                    .resolve_checks_origin(origin, self.dashboard, self.current_scope)
            })
    }
}

pub(super) struct Work {
    pub(super) binding: u64,
    subscription: ViewerFilesSubscription,
    // Preserve the wire representation only after Rust has decoded the REST
    // page. It can leave the bridge only after the revision reply succeeds.
    staged: Option<Arc<[u8]>>,
    graphql: bool,
}

impl Bridge {
    pub(super) fn viewer_key(&self, input: &mut Input<'_>) -> Option<u64> {
        if self.origin.scheme() == "https" {
            Some(u64::from_be_bytes(input.read()?))
        } else {
            self.viewers.first_key_value().map(|(key, _)| *key)
        }
    }

    pub(super) fn submit_viewer(
        &mut self,
        command: &Command,
        bytes: &[u8],
        callbacks: Option<Callbacks>,
    ) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        let viewer_actions = self.mode == Some(Mode::ViewerActions);
        let viewer_conversation = self.mode == Some(Mode::ViewerConversation);
        let integrated = self.mode == Some(Mode::Integrated);
        let direct = self.origin.scheme() == "https";
        let mut input = Input(bytes);
        if conversation::handles(command.code) {
            return if (viewer_conversation || integrated)
                && (self.viewer_fresh_reads || !conversation::requires_fresh_reads(command.code))
            {
                let Some(binding) = self.viewer_key(&mut input) else {
                    return STALE;
                };
                self.submit_conversation(
                    command,
                    binding,
                    input,
                    callbacks.expect("Conversation platform"),
                )
            } else {
                INVALID
            };
        }
        if viewer_actions && !matches!(command.code, BIND | CLEAR | CHECKS)
            || viewer_conversation
                && !(matches!(command.code, BIND | CLEAR)
                    || self.viewer_fresh_reads && command.code == CATALOG)
            || !(viewer_actions || integrated) && command.code == CHECKS
        {
            return INVALID;
        }
        if command.code == CLEAR {
            let binding = self.viewer_key(&mut input);
            if command.token != 0 || !input.0.is_empty() || direct && binding.is_none() {
                return INVALID;
            }
            let Some(binding) = binding else { return OK };
            self.cancel_viewer_binding_writes(scope, binding);
            self.viewers.remove(&binding);
            if viewer_actions {
                self.cancel_actions_writes(|physical, _| physical == scope);
                self.retire_logs();
            }
            if !direct
                && self.actions.as_ref().is_some_and(|actions| {
                    actions.is_active_on(scope) && (!integrated || actions.uses_viewer())
                })
            {
                self.cancel_actions();
            }
            let completions = self
                .pending
                .iter()
                .filter(|work| work.scope == scope && work.work.viewer_binding() == Some(binding))
                .filter_map(|work| self.coordinator.cancel(work.subscription))
                .collect();
            self.finish(completions, command, false, callbacks);
            return OK;
        }
        if command.token == 0 {
            return INVALID;
        }
        if self.pending.len() >= MAX_PENDING
            || !integrated
                && self.pending.iter().any(|work| {
                    matches!(work.work, PendingWork::Viewer(_) | PendingWork::Checks(_))
                })
            || self.pending.iter().any(|work| work.token == command.token)
            || self
                .actions
                .as_ref()
                .is_some_and(|actions| actions.owns_token(command.token))
        {
            return FULL;
        }

        if matches!(command.code, BIND | BIND_ADDRESS) {
            let Some(generation) = input.generation(scope.credential().session) else {
                return INVALID;
            };
            let opened = if direct && command.code == BIND_ADDRESS {
                if self.viewers.len() == MAX_VIEWERS || self.viewers.contains_key(&command.token) {
                    return FULL;
                }
                let (Some(owner), Some(repository), Some(number)) =
                    (input.text(), input.text(), input.id())
                else {
                    return INVALID;
                };
                if !input.0.is_empty() {
                    return INVALID;
                }
                ViewerReads::from_address(
                    self.runtime.number(),
                    generation,
                    DashboardAddress {
                        owner: owner.into(),
                        repository: repository.into(),
                        number,
                    },
                    &self.coordinator,
                )
            } else if !direct && command.code == BIND {
                if (viewer_actions || viewer_conversation || integrated) && !self.viewers.is_empty()
                {
                    return FULL;
                }
                let Some(reference) = input.reference() else {
                    return INVALID;
                };
                if !input.0.is_empty()
                    || reference.address.owner != "fixture"
                    || reference.address.repository != "project"
                    || reference.address.number != 1
                {
                    return INVALID;
                }
                ViewerReads::from_dashboard(
                    crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                    generation,
                    &reference,
                    &self.coordinator,
                )
            } else {
                return INVALID;
            };
            self.state.entered += 1;
            return match opened {
                Ok(mut reads) => {
                    reads.set_files_visible(
                        !viewer_actions && (!viewer_conversation || self.viewer_fresh_reads),
                    );
                    if !direct {
                        self.viewers.clear();
                    }
                    self.viewers.insert(
                        command.token,
                        Bound {
                            scope,
                            id: command.token,
                            generation,
                            reads,
                            line_attempts: Default::default(),
                        },
                    );
                    self.emit_terminal(scope, command.token, 0, 0, Arc::from([]));
                    OK
                }
                Err(error) => {
                    self.viewer_error(command, scope, command.token, error.into(), false, true);
                    OK
                }
            };
        }

        let Some(binding) = self.viewer_key(&mut input) else {
            return STALE;
        };
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        if command.code == CHECKS {
            return self.submit_checks(command, binding, generation, input);
        }
        let Some(bound) = self
            .viewers
            .get_mut(&binding)
            .filter(|bound| bound.scope == scope)
        else {
            return STALE;
        };
        let dashboard = DashboardScope {
            generation,
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
        };
        if let Err(error) = bound.reads.validate_origin(dashboard, &self.coordinator) {
            self.state.entered += 1;
            self.viewer_error(command, scope, command.token, error.into(), false, true);
            return OK;
        }
        let request = match command.code {
            CATALOG => {
                let after = match input.byte() {
                    Some(0) => None,
                    Some(1) => match input.text() {
                        Some(after) => Some(after),
                        None => return INVALID,
                    },
                    _ => return INVALID,
                };
                if !input.0.is_empty() {
                    return INVALID;
                }
                let refresh = if after.is_none() && bound.reads.catalog().is_some() {
                    bound.reads.refresh_files()
                } else {
                    Ok(())
                };
                refresh.and_then(|()| bound.reads.request_files()).and_then(|request| match request {
                    Some(request) if matches!(request.read(), ViewerRead::Files { after: cursor } if cursor.as_deref() == after) => Ok(request),
                    Some(request) => {
                        bound.reads.abandon(&request);
                        Err(ViewerError::InvalidCursor)
                    }
                    None => Err(ViewerError::InvalidCursor),
                })
            }
            PATCH => {
                let Some(number) = input.byte() else {
                    return INVALID;
                };
                let (Some(id), Some(base), Some(head)) = (input.text(), input.text(), input.text())
                else {
                    return INVALID;
                };
                if !input.0.is_empty() {
                    return INVALID;
                }
                let revision = DiffRevision {
                    id: id.into(),
                    base: base.into(),
                    head: head.into(),
                };
                if bound.reads.diff_revision() != Some(&revision) {
                    Err(ViewerError::DiffRevisionChanged)
                } else {
                    bound
                        .reads
                        .request_patch(usize::from(number))
                        .and_then(|request| request.ok_or(ViewerError::InvalidPatchPage))
                }
            }
            _ => return INVALID,
        };
        self.state.entered += 1;
        match request {
            Ok(request) => self.next_viewer(scope, command.token, binding, request, None, command),
            Err(error) => {
                self.viewer_error(command, scope, command.token, error.into(), false, true)
            }
        }
        OK
    }

    fn next_viewer(
        &mut self,
        scope: Scope,
        token: u64,
        binding: u64,
        request: ViewerRequest,
        staged: Option<Arc<[u8]>>,
        command: &Command,
    ) {
        let Some(bound) = self.viewers.get_mut(&binding) else {
            return;
        };
        let origin = self.origin.clone();
        let endpoints = ViewerFilesEndpoints {
            rest_origin: origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: origin,
            graphql_target: "/graphql".into(),
        };
        let graphql = !matches!(request.read(), ViewerRead::PatchPage { .. });
        let generation = bound.generation;
        match bound.reads.subscribe_files_read(
            &request,
            generation,
            &endpoints,
            &mut self.coordinator,
        ) {
            Ok(subscription) => self.pending.push(Pending {
                subscription: subscription.subscription(),
                scope,
                token,
                work: PendingWork::Viewer(Work {
                    binding,
                    subscription,
                    staged,
                    graphql,
                }),
            }),
            Err(error) => self.viewer_error(command, scope, token, error, false, graphql),
        }
    }

    pub(super) fn finish_viewer(
        &mut self,
        scope: Scope,
        token: u64,
        work: Work,
        completion: Completion,
        command: &Command,
        overflow: bool,
    ) {
        let Some(bound) = self
            .viewers
            .get_mut(&work.binding)
            .filter(|bound| bound.scope == scope)
        else {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        };
        let generation = bound.generation;
        let dashboard = DashboardScope {
            generation,
            catalog: crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
        };
        if let Err(error) = bound.reads.validate_origin(dashboard, &self.coordinator) {
            return self.viewer_error(command, scope, token, error.into(), false, work.graphql);
        }
        let raw = completion.result.as_ref().ok().cloned();
        match bound.reads.complete_files_read(
            &work.subscription,
            completion,
            generation,
            &self.coordinator,
        ) {
            Ok(Some(request)) => {
                self.next_viewer(scope, token, work.binding, request, raw, command)
            }
            Ok(None) => {
                let payload = work
                    .staged
                    .or(raw)
                    .expect("successful viewer reply has bytes");
                self.emit_terminal(scope, token, 0, 0, payload);
            }
            Err(error) => self.viewer_error(command, scope, token, error, overflow, work.graphql),
        }
    }

    pub(super) fn viewer_error(
        &mut self,
        command: &Command,
        scope: Scope,
        token: u64,
        error: ViewerFilesError,
        overflow: bool,
        graphql: bool,
    ) {
        let (code, value) = match error {
            ViewerFilesError::Viewer(ViewerError::Dashboard(CatalogError::ExpiredReference)) => {
                (10, 0)
            }
            ViewerFilesError::Viewer(ViewerError::Dashboard(_)) => (9, 0),
            ViewerFilesError::Viewer(ViewerError::DiffRevisionChanged) => (14, 0),
            ViewerFilesError::Viewer(ViewerError::ChecksHeadChanged) => (21, 0),
            ViewerFilesError::Viewer(ViewerError::Retired)
            | ViewerFilesError::Read(ReadError::Cancelled) => (1, 0),
            ViewerFilesError::Read(ReadError::HttpStatus(401)) => (3, 0),
            ViewerFilesError::Read(ReadError::HttpStatus(status)) => (16, u64::from(status)),
            ViewerFilesError::Read(ReadError::Transport(_)) if overflow => (4, 0),
            ViewerFilesError::Read(ReadError::Transport(_)) => (17, 0),
            ViewerFilesError::Read(ReadError::RateLimited(limit)) => {
                let retry = u64::try_from(limit.retry_at.as_millis()).unwrap_or(u64::MAX);
                let remaining = retry.saturating_sub(self.timeline.0.get());
                let code = match limit.kind {
                    LimitKind::Secondary => 6,
                    LimitKind::Primary if graphql => 11,
                    LimitKind::Primary => 5,
                };
                (code, command.unix_ms.saturating_add(remaining))
            }
            ViewerFilesError::GraphQl(_) => (15, 0),
            ViewerFilesError::MissingScope(ViewerScope::Project) => (52, 1),
            ViewerFilesError::MissingScope(ViewerScope::ReadOrg) => (52, 2),
            _ => (8, 0),
        };
        self.emit_terminal(scope, token, code, value, Arc::from([]));
    }
}
