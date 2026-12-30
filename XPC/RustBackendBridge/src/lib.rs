mod actions;
mod actions_writes;
mod dashboard;
mod dashboard_details;
pub mod host;
mod http;
mod logs;
mod scheduler;
mod scheduler_codec;
mod scheduler_fixture;
mod settings;
mod viewer;
mod viewer_writes;

use gh_rust_github_core::dashboard::DashboardCatalog;
use gh_rust_github_core::denial::Denial;
use gh_rust_github_core::reads::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const GITHUB_API_INSTALL_FLAG: u64 = 65_536;
const OK: u32 = 0;
const EMPTY: u32 = 1;
const INVALID: u32 = 2;
const FULL: u32 = 3;
const SMALL: u32 = 4;
const STALE: u32 = 5;
const FATAL: u32 = 6;
const MAX_BODY: usize = 256 * 1024;
const MAX_LARGE_BODY: usize = LARGE_RESPONSE_BYTES;
const MAX_PATCH_BODY: usize = PATCH_RESPONSE_BYTES;
const MAX_HEADERS: usize = 32 * 1024;
const MAX_PENDING: usize = 16;
const MAX_DASHBOARD_INPUT: usize = 4096;
const HTTP_COMPLETE: u32 = 7;
/// Starts a read whose response is bounded by `MAX_LARGE_BODY` instead of `MAX_BODY`.
const LARGE_START: u32 = 11;
/// Starts a read whose response is bounded by `MAX_PATCH_BODY` instead of `MAX_BODY`.
const PATCH_START: u32 = 12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    User,
    Dashboard,
    Settings,
    DashboardActions,
    ViewerActions,
    ViewerConversation,
    Scheduler,
    Integrated,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Id {
    high: u64,
    low: u64,
}

impl Id {
    fn number(self) -> u128 {
        (u128::from(self.high) << 64) | u128::from(self.low)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Scope {
    runtime: Id,
    account: Id,
    lease: Id,
}

impl Scope {
    fn credential(self) -> CredentialScope {
        CredentialScope {
            session: SessionIdentity(self.account.number()),
            lease: LeaseId(self.lease.number()),
        }
    }
}

#[repr(C)]
pub struct Bytes {
    bytes: *const u8,
    count: u32,
}

impl Bytes {
    unsafe fn view(&self, maximum: usize) -> Option<&[u8]> {
        let count = self.count as usize;
        if count == 0 {
            return Some(&[]);
        }
        if count > maximum || self.bytes.is_null() {
            return None;
        }
        Some(unsafe { std::slice::from_raw_parts(self.bytes, count) })
    }
}

#[repr(C)]
pub struct Command {
    scope: Scope,
    token: u64,
    instant_ms: u64,
    unix_ms: u64,
    tag: u32,
    code: u32,
    headers: Bytes,
    body: Bytes,
}

#[derive(Default)]
#[repr(C)]
pub struct Event {
    scope: Scope,
    token: u64,
    value: u64,
    tag: u32,
    code: u32,
    count: u32,
}

#[derive(Default)]
#[repr(C)]
pub struct State {
    entered: u64,
    attempts: u64,
    terminal: u64,
    wake_ms: u64,
}

struct Outgoing(Event, Arc<[u8]>);

struct WireAttempt {
    id: AttemptId,
    token: u64,
    scope: Scope,
    kind: ReadKind,
    maximum_body: usize,
}

#[derive(Default)]
struct Wire {
    scope: Option<Scope>,
    token: u64,
    attempts: Vec<WireAttempt>,
    events: VecDeque<Outgoing>,
    settings: bool,
    dashboard_details: bool,
    actions_writes: bool,
}

struct WireTransport(Rc<RefCell<Wire>>);

impl Transport for WireTransport {
    fn send(
        &mut self,
        id: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        let mut wire = self.0.borrow_mut();
        let physical = wire.scope.expect("installed scope");
        assert!(scope.lease() == Some(physical.credential().lease));
        let capacity = if wire.settings {
            settings::MAX_ATTEMPTS
        } else if wire.dashboard_details || wire.actions_writes {
            dashboard_details::MAX_ATTEMPTS
        } else {
            8
        };
        assert!(wire.attempts.len() < capacity);
        wire.token = wire
            .token
            .checked_add(1)
            .expect("attempt identity exhausted");
        let token = wire.token;
        let mut payload = request.target.as_bytes().to_vec();
        let code = match (request.kind, validator) {
            (ReadKind::GraphQl, None) => {
                assert_eq!(request.target, "/graphql");
                payload.extend(request.body.as_deref().expect("listing body"));
                assert!(payload.len() <= MAX_BODY);
                3
            }
            (ReadKind::Rest, Some(Validator::Etag(value))) => {
                payload.extend(value.as_bytes());
                1
            }
            (ReadKind::Rest, Some(Validator::LastModified(value))) => {
                payload.extend(value.as_bytes());
                2
            }
            (ReadKind::Rest, None) => 0,
            (ReadKind::GraphQl, Some(_)) => panic!("listing has no conditional validator"),
        };
        let (tag, maximum_body) = match request.maximum_response_bytes() {
            None => (1, MAX_BODY),
            Some(MAX_LARGE_BODY) => (LARGE_START, MAX_LARGE_BODY),
            Some(MAX_PATCH_BODY) => (PATCH_START, MAX_PATCH_BODY),
            Some(limit) => panic!("the host has no {limit} byte response limit"),
        };
        wire.attempts.push(WireAttempt {
            id,
            token,
            scope: physical,
            kind: request.kind,
            maximum_body,
        });
        wire.events.push_back(Outgoing(
            Event {
                scope: physical,
                token,
                tag,
                code,
                value: request.target.len() as u64,
                count: payload.len() as u32,
            },
            payload.into(),
        ));
    }

    fn cancel(&mut self, id: AttemptId) {
        let mut wire = self.0.borrow_mut();
        if let Some(index) = wire.attempts.iter().position(|attempt| attempt.id == id) {
            let attempt = wire.attempts.swap_remove(index);
            wire.events.push_back(Outgoing(
                Event {
                    scope: attempt.scope,
                    token: attempt.token,
                    tag: 2,
                    ..Event::default()
                },
                Arc::from([]),
            ));
        }
    }
}

#[derive(Clone)]
struct Timeline(Rc<Cell<u64>>);

impl Clock for Timeline {
    fn now(&self) -> Duration {
        Duration::from_millis(self.0.get())
    }
}

struct Pending {
    subscription: Subscription,
    scope: Scope,
    token: u64,
    work: PendingWork,
}

fn active_catalog<'a>(
    dashboard: &'a DashboardCatalog,
    scheduler: Option<&'a scheduler_fixture::Runtime>,
) -> &'a DashboardCatalog {
    scheduler.map_or(dashboard, |runtime| runtime.driver.catalog())
}

enum PendingWork {
    User,
    Dashboard(dashboard::Work),
    Viewer(viewer::Work),
    Checks(viewer::ChecksWork),
    Conversation(viewer::ConversationWork),
}

impl PendingWork {
    fn viewer_binding(&self) -> Option<u64> {
        match self {
            Self::Viewer(work) => Some(work.binding),
            Self::Checks(work) => Some(work.binding),
            Self::Conversation(work) => Some(work.binding),
            Self::User | Self::Dashboard(_) => None,
        }
    }
}

pub struct Bridge {
    runtime: Id,
    origin: Origin,
    mode: Option<Mode>,
    timeline: Timeline,
    coordinator: ReadCoordinator<Timeline, WireTransport>,
    wire: Rc<RefCell<Wire>>,
    pending: Vec<Pending>,
    dashboard: DashboardCatalog,
    viewers: BTreeMap<u64, viewer::Bound>,
    viewer_fresh_reads: bool,
    viewer_writes: Option<viewer_writes::Driver>,
    settings: Option<settings::Runtime>,
    /// The policy that denied the response being completed, when GitHub states it.
    denial: Option<Denial>,
    actions: Option<actions::Runtime>,
    actions_writes: Option<actions_writes::Driver>,
    logs: Option<logs::Runtime>,
    details: Option<dashboard_details::Runtime>,
    scheduler: Option<scheduler_fixture::Runtime>,
    state: State,
    closed: bool,
    poisoned: bool,
}

impl Bridge {
    fn new(runtime: Id) -> Self {
        let timeline = Timeline(Rc::new(Cell::new(0)));
        let wire = Rc::new(RefCell::new(Wire::default()));
        let coordinator = ReadCoordinator::new(
            timeline.clone(),
            WireTransport(wire.clone()),
            ReadPolicy::STANDARD,
        );
        Self {
            runtime,
            origin: Origin::new("https", "api.github.com", None),
            mode: None,
            timeline,
            coordinator,
            wire,
            pending: Vec::new(),
            dashboard: DashboardCatalog::new(runtime.number()),
            viewers: BTreeMap::new(),
            viewer_fresh_reads: false,
            viewer_writes: None,
            settings: None,
            denial: None,
            actions: None,
            actions_writes: None,
            logs: None,
            details: None,
            scheduler: None,
            state: State::default(),
            closed: false,
            poisoned: false,
        }
    }

    fn apply(
        &mut self,
        command: &Command,
        headers: &[u8],
        body: &[u8],
        callbacks: Option<settings::Callbacks>,
    ) -> u32 {
        if command.scope.runtime != self.runtime || self.closed {
            return STALE;
        }
        if matches!(
            self.mode,
            Some(
                Mode::Settings
                    | Mode::DashboardActions
                    | Mode::ViewerActions
                    | Mode::ViewerConversation
                    | Mode::Scheduler
                    | Mode::Integrated
            )
        ) && callbacks.is_none()
        {
            return INVALID;
        }
        if match command.tag {
            HTTP_COMPLETE | logs::COMPLETE | actions_writes::COMPLETE | viewer_writes::COMPLETE => {
                false
            }
            viewer_writes::SUBMIT => !headers.is_empty(),
            logs::SUBMIT => !headers.is_empty() || body.len() > MAX_DASHBOARD_INPUT,
            11 | 12 | 14 | actions::SUBMIT | actions_writes::SUBMIT | dashboard_details::SUBMIT => {
                !headers.is_empty() || body.len() > MAX_DASHBOARD_INPUT
            }
            13 => !headers.is_empty() || body.len() > settings::MAX_INPUT,
            scheduler_codec::COMMAND => {
                !headers.is_empty() || body.len() > scheduler_codec::MAX_INPUT
            }
            _ => !headers.is_empty() || !body.is_empty(),
        } {
            return INVALID;
        }
        // The POST marker emits no events and runs while Swift holds the physical lease lock.
        if command.tag == viewer_writes::POST_STARTED {
            return self.mark_viewer_post_started(command);
        }
        if command.tag == actions_writes::POST_STARTED {
            return self.mark_actions_post_started(command);
        }
        // The driver drains after every action. This also reserves enough room
        // for all terminal and cancellation events before admitting a command.
        if !self.wire.borrow().events.is_empty() {
            return FULL;
        }
        let now = command.instant_ms.max(self.timeline.0.get());
        self.timeline.0.set(now);
        let scope = command.scope;
        let current = self.wire.borrow().scope;
        let completions = match command.tag {
            1 => {
                let Ok(port) = u16::try_from(command.code) else {
                    return INVALID;
                };
                let enable_actions_writes = command.token & actions_writes::INSTALL_FLAG != 0;
                let enable_logs = command.token & logs::INSTALL_FLAG != 0;
                let enable_details = command.token & dashboard_details::INSTALL_FLAG != 0;
                let enable_viewer_writes = command.token & viewer_writes::INSTALL_FLAG != 0;
                let enable_viewer_fresh_reads =
                    command.token & viewer::FRESH_READS_INSTALL_FLAG != 0;
                let github_api = command.token & GITHUB_API_INSTALL_FLAG != 0;
                let mode = match command.token
                    & !(logs::INSTALL_FLAG
                        | dashboard_details::INSTALL_FLAG
                        | viewer::FRESH_READS_INSTALL_FLAG
                        | actions_writes::INSTALL_FLAG
                        | viewer_writes::INSTALL_FLAG
                        | GITHUB_API_INSTALL_FLAG)
                {
                    0 => Mode::User,
                    1 => Mode::Dashboard,
                    2 if callbacks.is_some() => Mode::Settings,
                    3 if callbacks.is_some() => Mode::DashboardActions,
                    4 if callbacks.is_some() => Mode::ViewerActions,
                    5 if callbacks.is_some() => Mode::ViewerConversation,
                    6 if callbacks.is_some() => Mode::Scheduler,
                    7 if callbacks.is_some() => Mode::Integrated,
                    _ => return INVALID,
                };
                let origin = if github_api {
                    if port != 0
                        || mode != Mode::Integrated
                        || !enable_actions_writes
                        || !enable_logs
                        || !enable_details
                        || !enable_viewer_fresh_reads
                        || !enable_viewer_writes
                    {
                        return INVALID;
                    }
                    Origin::new("https", "api.github.com", None)
                } else {
                    if port == 0 {
                        return INVALID;
                    }
                    Origin::new("http", "127.0.0.1", Some(port))
                };
                if scope.account.number() == 0
                    || scope.lease.number() == 0
                    || self.mode.is_some() && self.origin != origin
                    || self.mode.is_some_and(|selected| selected != mode)
                    || self.mode.is_some() && self.actions_writes.is_some() != enable_actions_writes
                    || self.mode.is_some() && self.logs.is_some() != enable_logs
                    || self.mode.is_some() && self.details.is_some() != enable_details
                    || self.mode.is_some() && self.viewer_fresh_reads != enable_viewer_fresh_reads
                    || (enable_logs || enable_actions_writes)
                        && !matches!(
                            mode,
                            Mode::DashboardActions | Mode::ViewerActions | Mode::Integrated
                        )
                    || enable_details && !matches!(mode, Mode::DashboardActions | Mode::Integrated)
                    || self.mode.is_some() && self.viewer_writes.is_some() != enable_viewer_writes
                    || enable_viewer_writes && !enable_viewer_fresh_reads
                    || enable_viewer_fresh_reads
                        && !matches!(mode, Mode::ViewerConversation | Mode::Integrated)
                {
                    return INVALID;
                }
                if let Some(previous) = current.filter(|previous| *previous != scope) {
                    if let Some(runtime) = &mut self.scheduler {
                        runtime
                            .driver
                            .detach(previous.credential(), &mut self.coordinator);
                    }
                }
                let Ok(completions) = self.coordinator.install_credentials(scope.credential())
                else {
                    return STALE;
                };
                if current != Some(scope) {
                    self.cancel_actions_writes(|physical, _| physical != scope);
                    self.cancel_viewer_writes(|physical, _| physical != scope);
                    self.forget_viewer_writes(|generation| {
                        generation.account != scope.credential().session
                    });
                    self.forget_actions_writes(|generation| {
                        generation.account != scope.credential().session
                    });
                    self.retire_logs();
                    self.viewers.clear();
                }
                if let Some(previous) = current.filter(|previous| previous.account != scope.account)
                {
                    self.dashboard.retire_account(previous.credential().session);
                }
                self.origin = origin.clone();
                self.mode = Some(mode);
                self.viewer_fresh_reads = enable_viewer_fresh_reads;
                if enable_viewer_writes && self.viewer_writes.is_none() {
                    self.viewer_writes = Some(viewer_writes::Driver::default());
                }
                if matches!(mode, Mode::Settings | Mode::Integrated) && self.settings.is_none() {
                    self.settings = Some(settings::Runtime::new(origin.clone()));
                    self.wire.borrow_mut().settings = true;
                }
                if matches!(
                    mode,
                    Mode::DashboardActions | Mode::ViewerActions | Mode::Integrated
                ) && self.actions.is_none()
                {
                    self.actions = Some(actions::Runtime::new(origin.clone()));
                }
                if enable_actions_writes && self.actions_writes.is_none() {
                    self.actions_writes = Some(actions_writes::Driver::new(origin.clone()));
                    self.wire.borrow_mut().actions_writes = true;
                }
                if enable_logs && self.logs.is_none() {
                    self.logs = Some(logs::Runtime::default());
                }
                if enable_details && self.details.is_none() {
                    let maximum_job_pages = if mode == Mode::Integrated { 4 } else { 1 };
                    self.details = Some(dashboard_details::Runtime::new(
                        origin.clone(),
                        maximum_job_pages,
                    ));
                    self.wire.borrow_mut().dashboard_details = true;
                }
                self.wire.borrow_mut().scope = Some(scope);
                if matches!(mode, Mode::Scheduler | Mode::Integrated) {
                    let runtime = self.scheduler.get_or_insert_with(|| {
                        scheduler_fixture::Runtime::new(self.runtime, self.timeline.clone(), origin)
                    });
                    if !runtime
                        .driver
                        .install(scope.credential(), &mut self.coordinator)
                    {
                        return STALE;
                    }
                }
                completions
            }
            2 | 3 if current == Some(scope) => {
                self.cancel_actions_writes(|physical, _| physical == scope);
                self.cancel_viewer_writes(|physical, _| physical == scope);
                if command.tag == 3 {
                    self.forget_viewer_writes(|generation| {
                        generation.account == scope.credential().session
                    });
                    self.forget_actions_writes(|generation| {
                        generation.account == scope.credential().session
                    });
                }
                if let Some(runtime) = &mut self.scheduler {
                    if command.tag == 2 {
                        runtime
                            .driver
                            .detach(scope.credential(), &mut self.coordinator);
                    } else {
                        runtime
                            .driver
                            .retire(scope.credential().session, &mut self.coordinator);
                    }
                }
                self.retire_logs();
                self.wire.borrow_mut().scope = None;
                self.viewers.clear();
                if command.tag == 2 {
                    self.coordinator.detach_credentials(scope.credential())
                } else {
                    self.dashboard.retire_account(scope.credential().session);
                    self.coordinator.reject_credentials(scope.credential())
                }
            }
            2 | 3 => return STALE,
            4 => {
                self.cancel_actions_writes(|physical, _| physical.account == scope.account);
                self.cancel_viewer_writes(|physical, _| physical.account == scope.account);
                self.forget_viewer_writes(|generation| {
                    generation.account == scope.credential().session
                });
                self.forget_actions_writes(|generation| {
                    generation.account == scope.credential().session
                });
                if let Some(runtime) = &mut self.scheduler {
                    runtime
                        .driver
                        .retire(scope.credential().session, &mut self.coordinator);
                }
                self.viewers
                    .retain(|_, viewer| viewer.scope.account != scope.account);
                if current.is_some_and(|active| active.account == scope.account) {
                    self.retire_logs();
                    self.wire.borrow_mut().scope = None;
                }
                self.dashboard.retire_account(scope.credential().session);
                self.coordinator
                    .retire_credentials(scope.credential().session)
            }
            scheduler_codec::COMMAND if self.scheduler.is_some() => {
                return self.scheduler_command(
                    command,
                    body,
                    callbacks.expect("Scheduler platform"),
                );
            }
            5 if matches!(self.mode, Some(Mode::User | Mode::Integrated)) => {
                return self.submit(command);
            }
            11 if matches!(
                self.mode,
                Some(
                    Mode::Dashboard
                        | Mode::DashboardActions
                        | Mode::ViewerActions
                        | Mode::ViewerConversation
                )
            ) =>
            {
                return self.submit_dashboard(command, body);
            }
            12 if matches!(
                self.mode,
                Some(Mode::Dashboard | Mode::DashboardActions | Mode::Integrated)
            ) =>
            {
                return self.resolve_dashboard(command, body);
            }
            13 if self.settings.is_some() => {
                return self.submit_settings(command, body, callbacks.unwrap());
            }
            14 if matches!(
                self.mode,
                Some(
                    Mode::Dashboard
                        | Mode::ViewerActions
                        | Mode::ViewerConversation
                        | Mode::Integrated
                )
            ) =>
            {
                return self.submit_viewer(command, body, callbacks);
            }
            actions::SUBMIT if self.actions.is_some() => return self.submit_actions(command, body),
            viewer_writes::SUBMIT if self.viewer_writes.is_some() => {
                return self.submit_viewer_write(command, body, callbacks.unwrap());
            }
            viewer_writes::COMPLETE if self.viewer_writes.is_some() => {
                return self.complete_viewer_write(command, headers, body, callbacks.unwrap());
            }
            actions_writes::SUBMIT if self.actions_writes.is_some() => {
                return self.submit_actions_write(command, body, callbacks.unwrap());
            }
            actions_writes::COMPLETE if self.actions_writes.is_some() => {
                return self.complete_actions_write(command, headers, body, callbacks.unwrap());
            }
            logs::SUBMIT if self.logs.is_some() => return self.submit_log(command, body),
            logs::COMPLETE if self.logs.is_some() => {
                return self.complete_log(command, headers, body);
            }
            dashboard_details::SUBMIT if self.details.is_some() => {
                return self.submit_dashboard_detail(command, body);
            }
            6 if self
                .actions_writes
                .as_ref()
                .is_some_and(|writes| writes.owns(command.token, scope)) =>
            {
                self.cancel_actions_write(command.token, scope);
                return OK;
            }
            6 if self
                .actions
                .as_ref()
                .is_some_and(|actions| actions.owns(scope, command.token)) =>
            {
                return self.cancel_actions();
            }
            6 if self
                .logs
                .as_ref()
                .is_some_and(|logs| logs.owns(scope, command.token)) =>
            {
                return self.cancel_log();
            }
            6 if self
                .details
                .as_ref()
                .is_some_and(|details| details.owns(scope, command.token)) =>
            {
                return self.cancel_dashboard_detail(command);
            }
            6 => {
                if self.scheduler.is_some() && self.cancel_scheduler_manual(command) == OK {
                    return OK;
                }
                if self.settings.is_some() && self.cancel_settings(command) == OK {
                    return OK;
                }
                if self.cancel_viewer_writes(|physical, token| {
                    physical == scope && token == command.token
                }) {
                    return OK;
                }
                let Some(pending) = self
                    .pending
                    .iter()
                    .find(|p| p.scope == scope && p.token == command.token)
                else {
                    return STALE;
                };
                self.coordinator
                    .cancel(pending.subscription)
                    .into_iter()
                    .collect()
            }
            HTTP_COMPLETE => return self.complete(command, headers, body, callbacks),
            8 if current == Some(scope) => {
                if self.mode == Some(Mode::Integrated) {
                    if let Some(runtime) = &mut self.scheduler {
                        runtime.driver.wake(&mut self.coordinator);
                    }
                }
                self.coordinator.wake_retries()
            }
            8 => return STALE,
            9 => {
                if let (Some(runtime), Some(active)) = (&mut self.scheduler, current) {
                    runtime
                        .driver
                        .retire(active.credential().session, &mut self.coordinator);
                }
                self.cancel_actions_writes(|_, _| true);
                self.cancel_viewer_writes(|_, _| true);
                self.retire_logs();
                self.closed = true;
                self.viewers.clear();
                self.wire.borrow_mut().scope = None;
                current.map_or_else(Vec::new, |active| {
                    self.coordinator.detach_credentials(active.credential())
                })
            }
            10 => panic!("signed fixture panic control"),
            _ => return INVALID,
        };
        self.synchronize_settings(command);
        self.finish(completions, command, false, callbacks);
        OK
    }

    fn submit(&mut self, command: &Command) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) || command.token == 0 {
            return STALE;
        }
        if self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|p| p.token == command.token)
        {
            return FULL;
        }
        let read_scope = self
            .coordinator
            .scope(Partition::Authenticated)
            .expect("active lease");
        let request = ReadRequest::new(
            self.origin.clone(),
            "/user",
            "signedFixtureUser",
            ReadKind::Rest,
            None,
        );
        self.state.entered += 1;
        match self.coordinator.subscribe(read_scope, request) {
            Ok(subscription) => self.pending.push(Pending {
                subscription,
                scope,
                token: command.token,
                work: PendingWork::User,
            }),
            Err(error) => self.terminal(scope, command.token, Err(error), command, false),
        }
        OK
    }

    fn complete(
        &mut self,
        command: &Command,
        headers: &[u8],
        body: &[u8],
        callbacks: Option<settings::Callbacks>,
    ) -> u32 {
        let scope = command.scope;
        let Some(index) = self
            .wire
            .borrow()
            .attempts
            .iter()
            .position(|attempt| attempt.scope == scope && attempt.token == command.token)
        else {
            return STALE;
        };
        if self.wire.borrow().scope != Some(scope) {
            return STALE;
        }
        let (kind, maximum_body) = {
            let attempt = &self.wire.borrow().attempts[index];
            (attempt.kind, attempt.maximum_body)
        };
        if body.len() > maximum_body {
            return INVALID;
        }
        let response = match command.code {
            0 | 1 if headers.is_empty() && body.is_empty() => Err(TransportFailure),
            200..=599 => {
                let Some(response) = http::response(
                    command.code as u16,
                    kind,
                    headers,
                    body,
                    self.timeline.0.get(),
                    command.unix_ms,
                ) else {
                    return INVALID;
                };
                Ok(response)
            }
            _ => return INVALID,
        };
        self.denial = (command.code == 403)
            .then(|| http::denial(headers, body))
            .flatten();
        let attempt = self.wire.borrow_mut().attempts.swap_remove(index);
        let completions = self.coordinator.complete(attempt.id, response);
        if command.code == 401 {
            if let Some(runtime) = &mut self.scheduler {
                runtime
                    .driver
                    .retire(scope.credential().session, &mut self.coordinator);
            }
        }
        self.finish(completions, command, command.code == 1, callbacks);
        if command.code == 401 {
            self.cancel_actions_writes(|physical, _| physical == scope);
            self.cancel_viewer_writes(|physical, _| physical == scope);
            self.forget_viewer_writes(|generation| {
                generation.account == scope.credential().session
            });
            self.forget_actions_writes(|generation| {
                generation.account == scope.credential().session
            });
            self.retire_logs();
            self.wire.borrow_mut().scope = None;
            self.viewers.clear();
            self.dashboard.retire_account(scope.credential().session);
            let rejected = self.coordinator.reject_credentials(scope.credential());
            self.synchronize_settings(command);
            self.finish(rejected, command, false, callbacks);
        }
        OK
    }

    fn finish(
        &mut self,
        completions: Vec<Completion>,
        command: &Command,
        overflow: bool,
        callbacks: Option<settings::Callbacks>,
    ) {
        for completion in completions {
            if self.viewer_writes.is_some() {
                self.finish_viewer_write_read(
                    &completion,
                    command,
                    overflow,
                    callbacks.expect("viewer writes platform"),
                );
            }
            if self.actions_writes.is_some() {
                self.finish_actions_write_read(
                    &completion,
                    command,
                    callbacks.expect("Actions platform"),
                );
            }
            if let Some(runtime) = &mut self.scheduler {
                runtime.complete(
                    &completion,
                    callbacks.expect("Scheduler platform"),
                    command.unix_ms,
                    &mut self.coordinator,
                );
            }
            if self.settings.is_some() {
                self.finish_settings(
                    &completion,
                    command,
                    overflow,
                    callbacks.expect("Settings platform"),
                );
            }
            if self.actions.is_some() {
                self.finish_actions(
                    &completion,
                    command,
                    overflow,
                    callbacks.expect("Actions platform"),
                );
            }
            if self.details.is_some() {
                self.finish_dashboard_detail(
                    &completion,
                    command,
                    overflow,
                    callbacks.expect("Dashboard details platform"),
                );
            }
            if let Some(index) = self
                .pending
                .iter()
                .position(|pending| pending.subscription == completion.subscription)
            {
                let pending = self.pending.swap_remove(index);
                match pending.work {
                    PendingWork::Dashboard(work) => self.finish_dashboard(
                        pending.scope,
                        pending.token,
                        work,
                        completion,
                        command,
                        overflow,
                    ),
                    PendingWork::Viewer(work) => self.finish_viewer(
                        pending.scope,
                        pending.token,
                        work,
                        completion,
                        command,
                        overflow,
                    ),
                    PendingWork::Checks(work) => self.finish_checks(
                        pending.scope,
                        pending.token,
                        work,
                        completion,
                        command,
                        overflow,
                        callbacks.expect("Checks platform"),
                    ),
                    PendingWork::Conversation(work) => self.finish_conversation(
                        pending.scope,
                        pending.token,
                        work,
                        completion,
                        command,
                        overflow,
                        callbacks.expect("Conversation platform"),
                    ),
                    PendingWork::User => self.terminal(
                        pending.scope,
                        pending.token,
                        completion.result,
                        command,
                        overflow,
                    ),
                }
            }
        }
        self.finish_scheduler_manual();
    }

    fn terminal(
        &mut self,
        scope: Scope,
        token: u64,
        result: Result<Arc<[u8]>, ReadError>,
        command: &Command,
        overflow: bool,
    ) {
        let (code, value, bytes) = match result {
            Ok(bytes) => (0, 0, bytes),
            Err(error) => {
                let (code, value) = match error {
                    ReadError::Cancelled => (1, 0),
                    ReadError::HttpStatus(401) => (3, 0),
                    ReadError::HttpStatus(403) => (7, 0),
                    ReadError::Transport(_) if overflow => (4, 0),
                    ReadError::RateLimited(limit) => {
                        let retry = u64::try_from(limit.retry_at.as_millis()).unwrap_or(u64::MAX);
                        let remaining = retry.saturating_sub(self.timeline.0.get());
                        let code = match limit.kind {
                            LimitKind::Secondary => 6,
                            LimitKind::Primary if self.mode == Some(Mode::Dashboard) => 11,
                            LimitKind::Primary
                                if matches!(
                                    self.mode,
                                    Some(
                                        Mode::Settings
                                            | Mode::DashboardActions
                                            | Mode::ViewerActions
                                            | Mode::Integrated
                                    )
                                ) && (limit.status == 200
                                    || limit.resource.as_deref() == Some("graphql")) =>
                            {
                                11
                            }
                            LimitKind::Primary => 5,
                        };
                        (code, command.unix_ms.saturating_add(remaining))
                    }
                    _ => (2, 0),
                };
                (code, value, Arc::from([]))
            }
        };
        self.emit_terminal(scope, token, code, value, bytes);
    }

    fn emit_terminal(&mut self, scope: Scope, token: u64, code: u32, value: u64, bytes: Arc<[u8]>) {
        self.state.terminal += 1;
        self.wire.borrow_mut().events.push_back(Outgoing(
            Event {
                scope,
                token,
                tag: 3,
                code,
                value,
                count: bytes.len() as u32,
            },
            bytes,
        ));
    }
}

// Buffer validity and exclusive handle ownership are the C caller's contract.
// Catch unwinds before returning and refuse any further work on a poisoned handle.
unsafe fn fenced(handle: *mut Bridge, operation: impl FnOnce(&mut Bridge) -> u32) -> u32 {
    let Some(bridge) = (unsafe { handle.as_mut() }) else {
        return INVALID;
    };
    if bridge.poisoned {
        return FATAL;
    }
    match catch_unwind(AssertUnwindSafe(|| operation(bridge))) {
        Ok(status) => status,
        Err(payload) => {
            bridge.poisoned = true;
            // Drop stays inside the ABI fence, including a panic payload with a destructor.
            if let Err(nested) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(nested);
            }
            FATAL
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gh_bridge_create(
    version: u32,
    command_size: u32,
    event_size: u32,
    runtime: Id,
) -> *mut Bridge {
    if version != 2
        || command_size as usize != size_of::<Command>()
        || event_size as usize != size_of::<Event>()
        || runtime.number() == 0
    {
        return std::ptr::null_mut();
    }
    catch_unwind(|| Box::into_raw(Box::new(Bridge::new(runtime)))).unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_bridge_apply(handle: *mut Bridge, command: *const Command) -> u32 {
    unsafe { apply_command(handle, command, None) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_bridge_apply_with_settings(
    handle: *mut Bridge,
    command: *const Command,
    convert: Option<settings::Conversion>,
    context: *mut std::ffi::c_void,
) -> u32 {
    let callbacks = convert.map(|convert| settings::Callbacks { convert, context });
    unsafe { apply_command(handle, command, callbacks) }
}

unsafe fn apply_command(
    handle: *mut Bridge,
    command: *const Command,
    callbacks: Option<settings::Callbacks>,
) -> u32 {
    if !command.is_aligned() {
        return INVALID;
    }
    unsafe {
        fenced(handle, |bridge| {
            let Some(command) = command.as_ref() else {
                return INVALID;
            };
            let Some(headers) = command.headers.view(MAX_HEADERS) else {
                return INVALID;
            };
            // `complete` applies the exact limit of the attempt that this response answers.
            let maximum_body = if command.tag == HTTP_COMPLETE {
                MAX_PATCH_BODY
            } else {
                MAX_BODY
            };
            let Some(body) = command.body.view(maximum_body) else {
                return INVALID;
            };
            bridge.apply(command, headers, body, callbacks)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_bridge_next(
    handle: *mut Bridge,
    event: *mut Event,
    out: *mut u8,
    capacity: u32,
) -> u32 {
    if event.is_null() || !event.is_aligned() || (out.is_null() && capacity != 0) {
        return INVALID;
    }
    unsafe {
        fenced(handle, |bridge| {
            let mut wire = bridge.wire.borrow_mut();
            let Some(head) = wire.events.front() else {
                return EMPTY;
            };
            if capacity < head.0.count {
                (*event).count = head.0.count;
                return SMALL;
            }
            let Outgoing(value, bytes) = wire.events.pop_front().unwrap();
            if !bytes.is_empty() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
            }
            if matches!(
                value.tag,
                1 | LARGE_START | PATCH_START | logs::START | actions_writes::START
            ) {
                bridge.state.attempts += 1;
            }
            event.write(value);
            OK
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_bridge_state(handle: *mut Bridge, state: *mut State) -> u32 {
    if state.is_null() || !state.is_aligned() {
        return INVALID;
    }
    unsafe {
        fenced(handle, |bridge| {
            let scheduler_wake = bridge
                .scheduler
                .as_ref()
                .filter(|_| bridge.mode == Some(Mode::Integrated))
                .and_then(|runtime| runtime.driver.next_wake());
            let wake_ms = bridge
                .coordinator
                .next_retry_at()
                .into_iter()
                .chain(scheduler_wake)
                .min()
                .and_then(|time| u64::try_from(time.as_millis()).ok())
                .unwrap_or(0);
            state.write(State {
                entered: bridge.state.entered,
                attempts: bridge.state.attempts,
                terminal: bridge.state.terminal,
                wake_ms,
            });
            OK
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_bridge_destroy(handle: *mut Bridge) {
    if !handle.is_null()
        && let Err(payload) =
            catch_unwind(AssertUnwindSafe(|| unsafe { drop(Box::from_raw(handle)) }))
    {
        std::mem::forget(payload);
    }
}

#[cfg(test)]
mod tests;
