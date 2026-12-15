use super::dashboard::Input;
use super::settings::Callbacks;
use super::{Bridge, Command, FULL, INVALID, MAX_PENDING, Mode, OK, Pending, PendingWork, STALE, Scope};
use gh_rust_github_core::dashboard::{CatalogError, DashboardCatalog, DashboardGeneration, DashboardReference};
use gh_rust_github_core::reads::{Clock, Completion, LimitKind, Origin, ReadCoordinator, ReadError, Transport};
use gh_rust_github_core::viewer::{
    DiffRevision, ViewerChecksAuthority, ViewerError, ViewerFilesEndpoints, ViewerFilesError, ViewerFilesSubscription,
    ViewerRead, ViewerReads, ViewerRequest,
};
use std::sync::Arc;

const BIND: u32 = 0;
const CATALOG: u32 = 1;
const PATCH: u32 = 2;
const CLEAR: u32 = 3;
const CHECKS: u32 = 4;
pub(super) const FRESH_READS_INSTALL_FLAG: u64 = 1024;

mod checks;
mod conversation;
pub(super) use checks::ChecksWork;
pub(super) use conversation::ConversationWork;

pub(super) struct Bound {
    pub scope: Scope,
    pub(super) id: u64,
    pub(super) reference: DashboardReference,
    pub(super) reads: ViewerReads,
    pub(super) line_attempts: super::viewer_writes::LineAttempts,
}

impl Bound {
    pub(super) fn checks_authority(
        &mut self,
        generation: DashboardGeneration,
        catalog: &DashboardCatalog,
        reads: &ReadCoordinator<impl Clock, impl Transport>,
    ) -> Option<ViewerChecksAuthority<'_>> {
        catalog.resolve(generation, &self.reference).ok()?;
        self.reads.checks_authority(generation, reads).ok()
    }
}

pub(super) struct Work {
    subscription: ViewerFilesSubscription,
    // Preserve the wire representation only after Rust has decoded the REST
    // page. It can leave the bridge only after the revision reply succeeds.
    staged: Option<Arc<[u8]>>,
    graphql: bool,
}

impl Bridge {
    pub(super) fn submit_viewer(&mut self, command: &Command, bytes: &[u8], callbacks: Option<Callbacks>) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        let viewer_actions = self.mode == Some(Mode::ViewerActions);
        let viewer_conversation = self.mode == Some(Mode::ViewerConversation);
        let integrated = self.mode == Some(Mode::Integrated);
        if conversation::handles(command.code) {
            return if (viewer_conversation || integrated) && (self.viewer_fresh_reads || !conversation::requires_fresh_reads(command.code)) {
                self.submit_conversation(command, Input(bytes), callbacks.expect("Conversation platform"))
            } else {
                INVALID
            };
        }
        if viewer_actions && !matches!(command.code, BIND | CLEAR | CHECKS)
            || viewer_conversation && !(matches!(command.code, BIND | CLEAR) || self.viewer_fresh_reads && command.code == CATALOG)
            || !(viewer_actions || integrated) && command.code == CHECKS
        {
            return INVALID;
        }
        if command.code == CLEAR {
            if command.token != 0 || !bytes.is_empty() {
                return INVALID;
            }
            self.cancel_viewer_writes(|physical, _| physical == scope);
            self.viewer = None;
            if viewer_actions {
                self.cancel_actions_writes(|physical, _| physical == scope);
                self.retire_logs();
            }
            if self.actions.as_ref().is_some_and(|actions| actions.is_active_on(scope) && (!integrated || actions.uses_viewer())) {
                self.cancel_actions();
            }
            let completions = self.pending.iter()
                .filter(|work| matches!(work.work, PendingWork::Viewer(_) | PendingWork::Checks(_)))
                .filter_map(|work| self.coordinator.cancel(work.subscription))
                .collect();
            self.finish(completions, command, false, callbacks);
            if viewer_conversation || integrated {
                self.cancel_viewer_conversation(scope, command, callbacks.expect("Conversation platform"));
            }
            return OK;
        }
        if command.token == 0 {
            return INVALID;
        }
        if self.pending.len() >= MAX_PENDING
            || !integrated && self.pending.iter().any(|work| matches!(work.work, PendingWork::Viewer(_) | PendingWork::Checks(_)))
            || self.pending.iter().any(|work| work.token == command.token)
            || self.actions.as_ref().is_some_and(|actions| actions.owns_token(command.token))
        {
            return FULL;
        }

        let mut input = Input(bytes);
        let Some(generation) = input.generation(scope.credential().session) else { return INVALID };
        if command.code == CHECKS {
            return self.submit_checks(command, generation, input);
        }
        if command.code == BIND {
            if (viewer_actions || viewer_conversation || integrated) && self.viewer.is_some() { return FULL; }
            let Some(reference) = input.reference() else { return INVALID };
            if !input.0.is_empty()
                || reference.address.owner != "fixture"
                || reference.address.repository != "project"
                || reference.address.number != 1
            {
                return INVALID;
            }
            self.state.entered += 1;
            return match ViewerReads::from_dashboard(crate::active_catalog(&self.dashboard, self.scheduler.as_ref()), generation, &reference, &self.coordinator) {
                Ok(mut reads) => {
                    reads.set_files_visible(!viewer_actions && (!viewer_conversation || self.viewer_fresh_reads));
                    self.viewer = Some(Bound { scope, id: command.token, reference, reads, line_attempts: Default::default() });
                    self.emit_terminal(scope, command.token, 0, 0, Arc::from([]));
                    OK
                }
                Err(error) => {
                    self.viewer_error(command, scope, command.token, error.into(), false, true);
                    OK
                }
            };
        }

        let Some(bound) = self.viewer.as_mut().filter(|bound| bound.scope == scope) else { return STALE };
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
                if !input.0.is_empty() { return INVALID; }
                bound.reads.request_files().and_then(|request| match request {
                    Some(request) if matches!(request.read(), ViewerRead::Files { after: cursor } if cursor.as_deref() == after) => Ok(request),
                    Some(request) => {
                        bound.reads.abandon(&request);
                        Err(ViewerError::InvalidCursor)
                    }
                    None => Err(ViewerError::InvalidCursor),
                })
            }
            PATCH => {
                let Some(number) = input.byte() else { return INVALID };
                let (Some(id), Some(base), Some(head)) = (input.text(), input.text(), input.text()) else { return INVALID };
                if !input.0.is_empty() { return INVALID; }
                let revision = DiffRevision { id: id.into(), base: base.into(), head: head.into() };
                if bound.reads.diff_revision() != Some(&revision) {
                    Err(ViewerError::DiffRevisionChanged)
                } else {
                    bound.reads.request_patch(usize::from(number))
                        .and_then(|request| request.ok_or(ViewerError::InvalidPatchPage))
                }
            }
            _ => return INVALID,
        };
        self.state.entered += 1;
        if let Err(error) = crate::active_catalog(&self.dashboard, self.scheduler.as_ref()).resolve(generation, &bound.reference) {
            self.viewer = None;
            self.viewer_error(command, scope, command.token, ViewerError::Dashboard(error).into(), false, true);
            return OK;
        }
        match request {
            Ok(request) => self.next_viewer(scope, command.token, request, None, command),
            Err(error) => self.viewer_error(command, scope, command.token, error.into(), false, true),
        }
        OK
    }

    fn next_viewer(
        &mut self,
        scope: Scope,
        token: u64,
        request: ViewerRequest,
        staged: Option<Arc<[u8]>>,
        command: &Command,
    ) {
        let Some(bound) = self.viewer.as_mut() else { return };
        let origin = Origin::new("http", "127.0.0.1", self.port);
        let endpoints = ViewerFilesEndpoints {
            rest_origin: origin.clone(),
            rest_base_path: String::new(),
            graphql_origin: origin,
            graphql_target: "/graphql".into(),
        };
        let graphql = !matches!(request.read(), ViewerRead::PatchPage { .. });
        let generation = bound.reference.generation;
        match bound.reads.subscribe_files_read(&request, generation, &endpoints, &mut self.coordinator) {
            Ok(subscription) => self.pending.push(Pending {
                subscription: subscription.subscription(), scope, token,
                work: PendingWork::Viewer(Work { subscription, staged, graphql }),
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
        let Some(bound) = self.viewer.as_mut().filter(|bound| bound.scope == scope) else {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        };
        let generation = bound.reference.generation;
        if let Err(error) = crate::active_catalog(&self.dashboard, self.scheduler.as_ref()).resolve(generation, &bound.reference) {
            self.viewer = None;
            return self.viewer_error(command, scope, token, ViewerError::Dashboard(error).into(), false, work.graphql);
        }
        let raw = completion.result.as_ref().ok().cloned();
        match bound.reads.complete_files_read(&work.subscription, completion, generation, &self.coordinator) {
            Ok(Some(request)) => self.next_viewer(scope, token, request, raw, command),
            Ok(None) => {
                let payload = work.staged.or(raw).expect("successful viewer reply has bytes");
                self.emit_terminal(scope, token, 0, 0, payload);
            }
            Err(error) => self.viewer_error(command, scope, token, error, overflow, work.graphql),
        }
    }

    pub(super) fn viewer_error(
        &mut self, command: &Command, scope: Scope, token: u64, error: ViewerFilesError, overflow: bool, graphql: bool,
    ) {
        let (code, value) = match error {
            ViewerFilesError::Viewer(ViewerError::Dashboard(CatalogError::ExpiredReference)) => (10, 0),
            ViewerFilesError::Viewer(ViewerError::Dashboard(_)) => (9, 0),
            ViewerFilesError::Viewer(ViewerError::DiffRevisionChanged) => (14, 0),
            ViewerFilesError::Viewer(ViewerError::ChecksHeadChanged) => (21, 0),
            ViewerFilesError::Viewer(ViewerError::Retired) | ViewerFilesError::Read(ReadError::Cancelled) => (1, 0),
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
            _ => (8, 0),
        };
        self.emit_terminal(scope, token, code, value, Arc::from([]));
    }
}
