//! Dedicated retry fixture routing. Shared bridge dispatch consumes the typed outputs.

use super::dashboard::Input;
use super::{MAX_BODY, MAX_PENDING, Scope, http};
use gh_rust_github_core::actions_writes::{
    ActionsWrites, Confirmation, DisplayedRun, ResolvedRetry, RetryAccepted, RetryAuthority,
    RetryEffect, RetryEffectRequest, RetryEffectResponse, RetryError, RetryProgress, RetryTarget,
    RunRead,
};
use gh_rust_github_core::dashboard::{DashboardAddress, DashboardGeneration};
use gh_rust_github_core::dashboard_details::attempts::retry::{self, RetryJobPages};
use gh_rust_github_core::dashboard_details::attempts::{
    ActionsOrigin, ActionsReadError, ActionsReadResult, ActionsReadTerminal, ActionsScopes,
};
use gh_rust_github_core::dashboard_details::{DetailEndpoints, DetailError, DetailFields};
use gh_rust_github_core::reads::{
    Clock, Completion, Origin, ReadCoordinator, ReadError, ReadKind, ReadRequest, Subscription,
    Transport, TransportFailure,
};
use std::collections::{BTreeMap, VecDeque};
use std::time::SystemTime;

pub(super) const INSTALL_FLAG: u64 = 16_384;
pub(super) const SUBMIT: u32 = 32;
pub(super) const POST_STARTED: u32 = 33;
pub(super) const COMPLETE: u32 = 34;
pub(super) const START: u32 = 9;
pub(super) const TERMINAL: u32 = 40;

const SELECTION_PREFIX: u128 = 0x6768_5f61_6374_696f << 64;
const SELECTION_LIMIT: usize = 256;
const MAX_INPUT: usize = 4096;
const DIRECT_TOKEN_BIT: u64 = 1 << 63;

pub(super) enum Output {
    Read(ReadRequest),
    Direct(Direct),
    Terminal(Terminal),
}

pub(super) enum Terminal {
    Accepted(RetryAccepted),
    Confirmed(bool),
    Failed(RetryError),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DirectKind {
    Access = 0,
    Current = 1,
    Confirmation = 2,
    Mutation = 3,
}

pub(super) struct Direct {
    pub token: u64,
    pub kind: DirectKind,
    pub target: String,
    pub body: Vec<u8>,
}

pub(super) struct Submission {
    pub generation: DashboardGeneration,
    pub command: u128,
    pub target: RetryTarget,
    pub confirm: bool,
}

impl Submission {
    pub fn decode(scope: Scope, code: u32, bytes: &[u8], github: bool) -> Option<Self> {
        if bytes.len() > MAX_INPUT {
            return None;
        }
        let mut input = Input(bytes);
        let generation = input.generation(scope.credential().session)?;
        let command = uuid(&mut input)?;
        let target = match code {
            0 | 2 => RetryTarget::DashboardJob {
                reference: input.reference()?,
                run_id: input.id()?,
                job_id: input.id()?,
            },
            1 | 3 => RetryTarget::FailedJobs {
                selection: uuid(&mut input)?,
                address: DashboardAddress {
                    owner: input.text()?.into(),
                    repository: input.text()?.into(),
                    number: input.id()?,
                },
            },
            _ => return None,
        };
        let address = match &target {
            RetryTarget::DashboardJob { reference, .. } => &reference.address,
            RetryTarget::FailedJobs { address, .. } => address,
        };
        (input.0.is_empty()
            && command != 0
            && (github
                || (address.owner == "fixture"
                    && address.repository == "project"
                    && address.number == 1)))
            .then_some(Self {
                generation,
                command,
                target,
                confirm: code >= 2,
            })
    }
}

fn uuid(input: &mut Input<'_>) -> Option<u128> {
    let (bytes, rest) = input.0.split_at_checked(16)?;
    input.0 = rest;
    Some(u128::from_be_bytes(bytes.try_into().ok()?))
}

struct Selection {
    id: u128,
    origin: ActionsOrigin,
    generation: DashboardGeneration,
    display: DisplayedRun,
}

struct Authority<'a, C, T> {
    coordinator: &'a ReadCoordinator<C, T>,
    scopes: ActionsScopes<'a>,
    selections: &'a VecDeque<Selection>,
}

impl<C: Clock, T: Transport> RetryAuthority for Authority<'_, C, T> {
    fn resolve(&self, target: &RetryTarget) -> Result<ResolvedRetry, RetryError> {
        let (origin, displayed_run) = match target {
            RetryTarget::DashboardJob { reference, .. } => {
                (ActionsOrigin::Dashboard(reference.clone()), None)
            }
            RetryTarget::FailedJobs { selection, address } => {
                let issued = self
                    .selections
                    .iter()
                    .find(|issued| issued.id == *selection && issued.origin.address() == address)
                    .ok_or(RetryError::ExpiredReference)?;
                (issued.origin.clone(), Some(issued.display))
            }
        };
        let scope = retry::origin_scope(&origin, self.coordinator, self.scopes)
            .map_err(RetryError::Read)?;
        Ok(ResolvedRetry {
            origin,
            scope,
            displayed_run,
        })
    }
}

struct Work {
    scope: Scope,
    generation: DashboardGeneration,
    effect: RetryEffect,
    route: Route,
}

enum Route {
    Read {
        subscription: Option<Subscription>,
        jobs: Option<RetryJobPages>,
    },
    Direct {
        token: u64,
        kind: DirectKind,
    },
}

pub(super) struct Driver {
    writes: ActionsWrites,
    selections: VecDeque<Selection>,
    work: BTreeMap<u64, Work>,
    endpoints: DetailEndpoints,
    direct_sequence: u64,
}

impl Driver {
    pub fn new(origin: Origin) -> Self {
        Self {
            writes: ActionsWrites::default(),
            selections: VecDeque::new(),
            work: BTreeMap::new(),
            endpoints: DetailEndpoints {
                rest_origin: origin.clone(),
                rest_base_path: String::new(),
                graphql_origin: origin,
                graphql_target: "/graphql".into(),
                maximum_response_bytes: MAX_BODY,
                maximum_job_pages: 4,
            },
            direct_sequence: 0,
        }
    }

    /// Issue only from the successful original diagnostics terminal. The
    /// caller checks publication on the same live peer before encoding the ID.
    pub fn issue_selection(
        &mut self,
        scope: Scope,
        token: u64,
        generation: DashboardGeneration,
        terminal: &ActionsReadTerminal,
        now: SystemTime,
    ) {
        let Ok(ActionsReadResult::Details {
            run,
            viewer_can_retry,
            ..
        }) = &terminal.result
        else {
            return;
        };
        if self.selections.len() == SELECTION_LIMIT {
            let _ = self.selections.pop_front();
        }
        self.selections.push_back(Selection {
            id: scope.runtime.number() ^ (SELECTION_PREFIX | u128::from(token)),
            origin: terminal.origin.clone(),
            generation,
            display: DisplayedRun {
                id: run.id,
                attempt: run.attempt,
                failed: run.status == "completed" && run.conclusion.as_deref() == Some("failure"),
                retry_limit_reached: run.retry_limit_reached(now),
                viewer_can_retry: *viewer_can_retry,
            },
        });
    }

    pub fn submit<C: Clock, T: Transport>(
        &mut self,
        token: u64,
        scope: Scope,
        submission: Submission,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
    ) -> Output {
        if self.work.contains_key(&token) || self.work.len() >= MAX_PENDING {
            return Output::Terminal(Terminal::Failed(RetryError::CapacityExceeded));
        }
        let authority = Authority {
            coordinator,
            scopes,
            selections: &self.selections,
        };
        let next = if submission.confirm {
            self.writes
                .confirm(&authority, submission.command, &submission.target)
        } else {
            self.writes
                .start(&authority, submission.command, submission.target)
                .map(Confirmation::Read)
        };
        match next {
            Ok(Confirmation::Read(effect)) => self.queue(
                token,
                scope,
                submission.generation,
                effect,
                coordinator,
                scopes,
            ),
            Ok(Confirmation::Confirmed(confirmed)) => {
                Output::Terminal(Terminal::Confirmed(confirmed))
            }
            Err(error) => Output::Terminal(Terminal::Failed(error)),
        }
    }

    fn queue<C: Clock, T: Transport>(
        &mut self,
        token: u64,
        scope: Scope,
        generation: DashboardGeneration,
        effect: RetryEffect,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
    ) -> Output {
        let authority = Authority {
            coordinator,
            scopes,
            selections: &self.selections,
        };
        if let Err(error) = self.writes.admit(&authority, effect.id()) {
            let _ = self.writes.abandon(effect.id());
            return Output::Terminal(Terminal::Failed(error));
        }
        let (route, output) = match effect.request() {
            RetryEffectRequest::GetRun {
                id,
                mode: RunRead::Preflight,
            } => (
                Route::Read {
                    subscription: None,
                    jobs: None,
                },
                Output::Read(retry::initial_run(&self.endpoints, effect.address(), id)),
            ),
            RetryEffectRequest::CheckOriginalJob {
                run_id,
                attempt,
                job_id,
            } => {
                let jobs =
                    RetryJobPages::new(self.endpoints.maximum_job_pages, run_id, attempt, job_id);
                let request = jobs.request(&self.endpoints, effect.address());
                (
                    Route::Read {
                        subscription: None,
                        jobs: Some(jobs),
                    },
                    Output::Read(request),
                )
            }
            request => {
                let (kind, target, body) = match request {
                    RetryEffectRequest::RefreshAccess => {
                        let query = retry::fresh_access(&self.endpoints, effect.address());
                        (
                            DirectKind::Access,
                            query.target,
                            query.body.expect("permission query"),
                        )
                    }
                    RetryEffectRequest::GetRun {
                        mode: RunRead::Current,
                        ..
                    } => (
                        DirectKind::Current,
                        effect.rest_path().expect("current run path"),
                        Vec::new(),
                    ),
                    RetryEffectRequest::GetRun {
                        mode: RunRead::Confirmation,
                        ..
                    } => (
                        DirectKind::Confirmation,
                        effect.rest_path().expect("confirmation run path"),
                        Vec::new(),
                    ),
                    RetryEffectRequest::Post(_) => (
                        DirectKind::Mutation,
                        effect.rest_path().expect("mutation path"),
                        Vec::new(),
                    ),
                    _ => unreachable!(),
                };
                self.direct_sequence += 1;
                let direct = DIRECT_TOKEN_BIT | self.direct_sequence;
                (
                    Route::Direct {
                        token: direct,
                        kind,
                    },
                    Output::Direct(Direct {
                        token: direct,
                        kind,
                        target,
                        body,
                    }),
                )
            }
        };
        self.work.insert(
            token,
            Work {
                scope,
                generation,
                effect,
                route,
            },
        );
        output
    }

    /// The bridge subscribes using the original read scope. An immediate
    /// coordinator denial can be delivered through receive_read with no token.
    pub fn bind_read(&mut self, token: u64, attached: Subscription) {
        if let Some(Work {
            route: Route::Read { subscription, .. },
            ..
        }) = self.work.get_mut(&token)
        {
            *subscription = Some(attached);
        }
    }

    pub fn read_owner(&self, completion: &Completion) -> Option<(u64, Scope, DashboardGeneration)> {
        self.work.iter().find_map(|(&token, work)| {
            matches!(work.route, Route::Read { subscription: Some(id), .. } if id == completion.subscription)
                .then_some((token, work.scope, work.generation))
        })
    }

    pub fn direct_owner(&self, scope: Scope, direct: u64) -> Option<(u64, DashboardGeneration)> {
        self.work.iter().find_map(|(&token, work)| {
            (work.scope == scope
                && matches!(work.route, Route::Direct { token, .. } if token == direct))
            .then_some((token, work.generation))
        })
    }

    pub fn owns(&self, token: u64, scope: Scope) -> bool {
        self.work
            .get(&token)
            .is_some_and(|work| work.scope == scope)
    }

    pub fn mark_post_started<C: Clock, T: Transport>(
        &mut self,
        scope: Scope,
        direct: u64,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
    ) -> Result<(), RetryError> {
        let (token, _) = self
            .direct_owner(scope, direct)
            .ok_or(RetryError::Cancelled)?;
        let work = &self.work[&token];
        if !matches!(
            work.route,
            Route::Direct {
                kind: DirectKind::Mutation,
                ..
            }
        ) {
            return Err(RetryError::Cancelled);
        }
        let authority = Authority {
            coordinator,
            scopes,
            selections: &self.selections,
        };
        self.writes.mark_post_started(&authority, work.effect.id())
    }

    pub fn receive_read<C: Clock, T: Transport>(
        &mut self,
        token: u64,
        body: Result<&[u8], ReadError>,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
        fields: &impl DetailFields,
        now: SystemTime,
    ) -> Option<Output> {
        let work = self.work.get_mut(&token)?;
        let Route::Read { subscription, jobs } = &mut work.route else {
            return None;
        };
        *subscription = None;
        let response = match jobs {
            None => RetryEffectResponse::Run(
                body.map_err(ActionsReadError::from)
                    .and_then(|bytes| retry::decode_run(bytes, fields, MAX_BODY)),
            ),
            Some(jobs) => {
                let authority = Authority {
                    coordinator,
                    scopes,
                    selections: &self.selections,
                };
                let membership = body
                    .map_err(ActionsReadError::from)
                    .and_then(|bytes| jobs.receive(bytes, fields, MAX_BODY));
                match membership {
                    Ok(None) => {
                        if let Err(error) = self.writes.revalidate(&authority, work.effect.id()) {
                            let _ = self.writes.abandon(work.effect.id());
                            self.work.remove(&token);
                            return Some(Output::Terminal(Terminal::Failed(error)));
                        }
                        return Some(Output::Read(
                            jobs.request(&self.endpoints, work.effect.address()),
                        ));
                    }
                    Ok(Some(found)) => RetryEffectResponse::OriginalJob(Ok(found)),
                    Err(error) => RetryEffectResponse::OriginalJob(Err(error)),
                }
            }
        };
        self.complete(token, response, coordinator, scopes, now)
    }

    pub fn receive_direct<C: Clock, T: Transport>(
        &mut self,
        token: u64,
        reply: DirectReply<'_>,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
        fields: &impl DetailFields,
        now: SystemTime,
    ) -> Option<Output> {
        let work = self.work.get(&token)?;
        let Route::Direct { kind, .. } = work.route else {
            return None;
        };
        let result = reply.result(kind);
        let response = match kind {
            DirectKind::Mutation => RetryEffectResponse::Post(result.map(|status| status.status)),
            DirectKind::Access => RetryEffectResponse::Access(
                result
                    .map_err(ActionsReadError::from)
                    .and_then(|reply| retry::decode_access(&reply.body, fields, MAX_BODY)),
            ),
            DirectKind::Current | DirectKind::Confirmation => RetryEffectResponse::Run(
                result
                    .map_err(ActionsReadError::from)
                    .and_then(|reply| retry::decode_run(&reply.body, fields, MAX_BODY)),
            ),
        };
        self.complete(token, response, coordinator, scopes, now)
    }

    fn complete<C: Clock, T: Transport>(
        &mut self,
        token: u64,
        response: RetryEffectResponse,
        coordinator: &ReadCoordinator<C, T>,
        scopes: ActionsScopes<'_>,
        now: SystemTime,
    ) -> Option<Output> {
        let work = self.work.remove(&token)?;
        let authority = Authority {
            coordinator,
            scopes,
            selections: &self.selections,
        };
        Some(
            match self
                .writes
                .complete(&authority, work.effect.id(), response, now)?
            {
                RetryProgress::Effect(next) => self.queue(
                    token,
                    work.scope,
                    work.generation,
                    next,
                    coordinator,
                    scopes,
                ),
                terminal => Output::Terminal(terminal_result(terminal)),
            },
        )
    }

    pub fn read_scope(&self, token: u64) -> Option<gh_rust_github_core::reads::ReadScope> {
        self.work.get(&token).map(|work| work.effect.scope())
    }

    /// Physical detach cancels its effects but retains logical receipts for a
    /// same-incarnation reconnect. Logical retirement also drops selections.
    pub fn pending(
        &self,
        matches: impl Fn(Scope, DashboardGeneration) -> bool,
    ) -> Vec<(u64, Scope)> {
        self.work
            .iter()
            .filter_map(|(&token, work)| {
                matches(work.scope, work.generation).then_some((token, work.scope))
            })
            .collect()
    }

    pub fn cancel(&mut self, token: u64) -> Option<(Abort, Terminal)> {
        let work = self.work.remove(&token)?;
        let abort = match work.route {
            Route::Read { subscription, .. } => Abort::Read(subscription),
            Route::Direct { token, .. } => Abort::Direct(token),
        };
        Some((
            abort,
            terminal_result(self.writes.abandon(work.effect.id())?),
        ))
    }

    /// Cancel caller effects before retiring their logical generation.
    pub fn retire(&mut self, matches: impl Fn(DashboardGeneration) -> bool) {
        self.selections.retain(|entry| !matches(entry.generation));
        let terminals = self.writes.retire(matches);
        debug_assert!(terminals.is_empty());
    }
}

pub(super) enum Abort {
    Read(Option<Subscription>),
    Direct(u64),
}

fn terminal_result(progress: RetryProgress) -> Terminal {
    match progress {
        RetryProgress::Write(Ok(accepted)) => Terminal::Accepted(accepted),
        RetryProgress::Confirmation(Ok(confirmed)) => Terminal::Confirmed(confirmed),
        RetryProgress::Write(Err(error)) | RetryProgress::Confirmation(Err(error)) => {
            Terminal::Failed(error)
        }
        RetryProgress::Effect(_) => unreachable!(),
    }
}

pub(super) struct DirectReply<'a> {
    pub code: u32,
    pub headers: &'a [u8],
    pub body: &'a [u8],
    pub monotonic_ms: u64,
    pub wall_ms: u64,
}

impl DirectReply<'_> {
    fn result(self, kind: DirectKind) -> Result<gh_rust_github_core::reads::Response, ReadError> {
        let status = u16::try_from(self.code)
            .ok()
            .filter(|status| (200..=599).contains(status))
            .ok_or(ReadError::Transport(TransportFailure))?;
        let representation = if kind == DirectKind::Access {
            ReadKind::GraphQl
        } else {
            ReadKind::Rest
        };
        let reply = http::response(
            status,
            representation,
            self.headers,
            self.body,
            self.monotonic_ms,
            self.wall_ms,
        )
        .ok_or(ReadError::Transport(TransportFailure))?;
        if let Some(limit) = reply.rate_limit {
            return Err(ReadError::RateLimited(limit));
        }
        if kind != DirectKind::Mutation && !(200..300).contains(&status) {
            return Err(ReadError::HttpStatus(status));
        }
        Ok(reply)
    }
}

/// The terminal's eight-bit reason and optional HTTP status use the existing
/// typed Swift failures. Throttles stay on the bridge's shared terminal path.
pub(super) fn failure(error: RetryError) -> Result<(u8, u16), ReadError> {
    use RetryError as E;
    Ok(match error {
        E::AlreadySubmitted => (2, 0),
        E::CapacityExceeded => (3, 0),
        E::RetryInProgress => (4, 0),
        E::ExpiredReference
        | E::Read(ActionsReadError::ExpiredReference | ActionsReadError::StaleGeneration) => (5, 0),
        E::ChangedSession | E::Read(ActionsReadError::ChangedSession) => (6, 0),
        E::Cancelled => (7, 0),
        E::UnsupportedCheck => (8, 0),
        E::ChangedHead => (9, 0),
        E::RunChanged => (10, 0),
        E::RetryLimitReached => (11, 0),
        E::RetryNotPermitted => (12, 0),
        E::SignedOut | E::Read(ActionsReadError::Detail(DetailError::Unauthenticated)) => (13, 0),
        E::PostStatus(status) => (14, status),
        E::Uncertain { .. } => (15, 0),
        E::Read(ActionsReadError::StaleReference) => (16, 0),
        E::Read(ActionsReadError::PermissionDenied) => (17, 403),
        E::Read(ActionsReadError::ResourceUnavailable(status)) => (17, status),
        E::Read(ActionsReadError::Detail(DetailError::Read(ReadError::HttpStatus(status))))
            if status != 401 =>
        {
            (17, status)
        }
        E::Read(ActionsReadError::Detail(DetailError::Read(error))) => return Err(error),
        E::RateLimited(limit) => return Err(ReadError::RateLimited(limit)),
        _ => (18, 0),
    })
}

use super::settings::Callbacks;
use super::{Bridge, Command, Event, INVALID, OK, Outgoing, STALE};
use gh_rust_github_core::dashboard_details::DashboardScope;
use gh_rust_github_core::dashboard_details::attempts::ViewerActionsAuthority;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

fn now(command: &Command) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(command.unix_ms)
}

fn scopes<'a>(
    catalog: &'a gh_rust_github_core::dashboard::DashboardCatalog,
    generation: DashboardGeneration,
    viewer: Option<&'a dyn ViewerActionsAuthority>,
) -> ActionsScopes<'a> {
    ActionsScopes {
        dashboard: DashboardScope {
            catalog,
            generation,
        },
        viewer,
    }
}

impl Bridge {
    pub(super) fn submit_actions_write(
        &mut self,
        command: &Command,
        bytes: &[u8],
        callbacks: Callbacks,
    ) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        if command.code == 4 && command.token == 0 {
            let mut input = Input(bytes);
            let Some(generation) = input.generation(scope.credential().session) else {
                return INVALID;
            };
            if !input.0.is_empty() {
                return INVALID;
            }
            self.cancel_actions_writes(|physical, old| {
                physical.account == scope.account && old == generation
            });
            self.forget_actions_writes(|old| old == generation);
            return OK;
        }
        let Some(submission) =
            Submission::decode(scope, command.code, bytes, self.origin.scheme() == "https")
        else {
            return INVALID;
        };
        if command.token == 0 {
            return INVALID;
        }
        let generation = submission.generation;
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
        let authority = scopes(
            crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
            Some(&viewer),
        );
        let output = self.actions_writes.as_mut().unwrap().submit(
            command.token,
            scope,
            submission,
            &self.coordinator,
            authority,
        );
        self.state.entered += 1;
        self.route_actions_write(scope, command.token, generation, output, command, callbacks);
        OK
    }

    pub(super) fn mark_actions_post_started(&mut self, command: &Command) -> u32 {
        let scope = command.scope;
        if command.code != 0 || self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        let Some(writes) = &mut self.actions_writes else {
            return INVALID;
        };
        let Some((_, generation)) = writes.direct_owner(scope, command.token) else {
            return STALE;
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
        let authority = scopes(
            crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
            Some(&viewer),
        );
        match writes.mark_post_started(scope, command.token, &self.coordinator, authority) {
            Ok(()) => OK,
            Err(_) => STALE,
        }
    }

    pub(super) fn complete_actions_write(
        &mut self,
        command: &Command,
        headers: &[u8],
        body: &[u8],
        callbacks: Callbacks,
    ) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        let writes = self.actions_writes.as_mut().unwrap();
        let Some((token, generation)) = writes.direct_owner(scope, command.token) else {
            return STALE;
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
        let authority = scopes(
            crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
            Some(&viewer),
        );
        let reply = DirectReply {
            code: command.code,
            headers,
            body,
            monotonic_ms: self.timeline.0.get(),
            wall_ms: command.unix_ms,
        };
        if let Some(output) = writes.receive_direct(
            token,
            reply,
            &self.coordinator,
            authority,
            &callbacks.operation(token),
            now(command),
        ) {
            self.route_actions_write(scope, token, generation, output, command, callbacks);
        }
        OK
    }

    pub(super) fn finish_actions_write_read(
        &mut self,
        completion: &Completion,
        command: &Command,
        callbacks: Callbacks,
    ) {
        let writes = self.actions_writes.as_mut().unwrap();
        let Some((token, scope, generation)) = writes.read_owner(completion) else {
            return;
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
        let authority = scopes(
            crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
            generation,
            Some(&viewer),
        );
        let bytes = completion.result.as_deref().map_err(Clone::clone);
        if let Some(output) = writes.receive_read(
            token,
            bytes,
            &self.coordinator,
            authority,
            &callbacks.operation(token),
            now(command),
        ) {
            self.route_actions_write(scope, token, generation, output, command, callbacks);
        }
    }

    fn route_actions_write(
        &mut self,
        scope: Scope,
        token: u64,
        generation: DashboardGeneration,
        output: Output,
        command: &Command,
        callbacks: Callbacks,
    ) {
        match output {
            Output::Read(request) => {
                let writes = self.actions_writes.as_mut().unwrap();
                let read_scope = writes
                    .read_scope(token)
                    .expect("Actions work owns its read scope");
                match self.coordinator.subscribe(read_scope, request) {
                    Ok(subscription) => writes.bind_read(token, subscription),
                    Err(error) => {
                        let viewer = crate::viewer::ActionsAuthority {
                            viewers: &self.viewers,
                            physical: scope,
                            dashboard: DashboardScope {
                                catalog: crate::active_catalog(
                                    &self.dashboard,
                                    self.scheduler.as_ref(),
                                ),
                                generation,
                            },
                            current_scope: self
                                .coordinator
                                .scope(gh_rust_github_core::reads::Partition::Authenticated),
                        };
                        let authority = scopes(
                            crate::active_catalog(&self.dashboard, self.scheduler.as_ref()),
                            generation,
                            Some(&viewer),
                        );
                        if let Some(output) = writes.receive_read(
                            token,
                            Err(error),
                            &self.coordinator,
                            authority,
                            &callbacks.operation(token),
                            now(command),
                        ) {
                            self.route_actions_write(
                                scope, token, generation, output, command, callbacks,
                            );
                        }
                    }
                }
            }
            Output::Direct(effect) => {
                let value = effect.target.len() as u64;
                let mut payload = effect.target.into_bytes();
                payload.extend(effect.body);
                self.wire.borrow_mut().events.push_back(Outgoing(
                    Event {
                        scope,
                        token: effect.token,
                        value,
                        tag: START,
                        code: effect.kind as u32,
                        count: payload.len() as u32,
                    },
                    payload.into(),
                ));
            }
            Output::Terminal(Terminal::Failed(error)) => match failure(error) {
                Ok((reason, status)) => {
                    self.emit_actions_write_failure(scope, token, reason, status)
                }
                Err(error) => self.terminal(scope, token, Err(error), command, false),
            },
            Output::Terminal(Terminal::Confirmed(confirmed)) => {
                self.emit_terminal(
                    scope,
                    token,
                    TERMINAL,
                    1 + u64::from(confirmed),
                    Arc::from([]),
                );
            }
            Output::Terminal(Terminal::Accepted(accepted)) => {
                let cancelled = accepted.invalidate(&mut self.coordinator);
                self.emit_terminal(scope, token, TERMINAL, 0, Arc::from([]));
                self.finish(cancelled, command, false, Some(callbacks));
            }
        }
    }

    pub(super) fn cancel_actions_write(&mut self, token: u64, scope: Scope) {
        let Some((abort, terminal)) = self
            .actions_writes
            .as_mut()
            .and_then(|writes| writes.cancel(token))
        else {
            return;
        };
        match abort {
            Abort::Read(Some(subscription)) => {
                let _ = self.coordinator.cancel(subscription);
            }
            Abort::Read(None) => {}
            Abort::Direct(token) => self.wire.borrow_mut().events.push_back(Outgoing(
                Event {
                    scope,
                    token,
                    tag: 2,
                    ..Event::default()
                },
                Arc::from([]),
            )),
        }
        let Terminal::Failed(error) = terminal else {
            unreachable!("abandoned Actions write")
        };
        let (reason, status) = failure(error).expect("abandonment has a typed terminal");
        self.emit_actions_write_failure(scope, token, reason, status);
    }

    pub(super) fn cancel_actions_writes(
        &mut self,
        matches: impl Fn(Scope, DashboardGeneration) -> bool,
    ) {
        let Some(writes) = &self.actions_writes else {
            return;
        };
        for (token, scope) in writes.pending(matches) {
            self.cancel_actions_write(token, scope);
        }
    }

    pub(super) fn forget_actions_writes(&mut self, matches: impl Fn(DashboardGeneration) -> bool) {
        if let Some(writes) = &mut self.actions_writes {
            writes.retire(matches);
        }
    }

    fn emit_actions_write_failure(&mut self, scope: Scope, token: u64, reason: u8, status: u16) {
        let bytes: Arc<[u8]> = if status == 0 {
            Arc::from([])
        } else {
            Arc::from(status.to_be_bytes())
        };
        self.emit_terminal(scope, token, TERMINAL, 256 + u64::from(reason), bytes);
    }
}
