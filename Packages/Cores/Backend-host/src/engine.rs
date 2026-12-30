//! The engine thread. It owns the bridge and the session, so their state needs no locks.

use crate::Config;
use crate::credentials::{CliFailure, Token};
use crate::history::History;
use crate::transport::{Response, TransportError};
use crate::viewer::Address;
use gh_rust_backend_bridge::host::{HostBridge, HostCommand, HostEvent, HostScope};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use uuid::Uuid;

mod actions;
mod attempts;
mod dashboard;
mod diagnostics;
mod feed;
mod notifications;
mod session;
mod settings;
mod viewer;
mod viewer_writes;

use dashboard::{Dashboard, Query};
use feed::Feed;

/// `GH_BRIDGE_MAX_PENDING`. It also bounds the worker threads, abandoned ones included.
const MAX_WORKERS: usize = 16;

// `BackendBridge.h`.
const INSTALL: u32 = 1;
const RETIRE: u32 = 4;
const CANCEL: u32 = 6;
const SUBMIT: u32 = 5;
const HTTP: u32 = 7;
const WAKE: u32 = 8;
const CLOSE: u32 = 9;
const SCHEDULER: u32 = 19;
const START: u32 = 1;
const ABORT: u32 = 2;
const TERMINAL: u32 = 3;
const LARGE_START: u32 = 11;
const PATCH_START: u32 = 12;
const LOG_START: u32 = 4;
const WRITE_START: u32 = 9;
const VIEWER_WRITE_START: u32 = 10;
const SIGNED_OUT: u32 = 3;
const CANCELLED: u32 = 1;
const INTEGRATED: u64 = 7;
/// Action logs, dashboard details, fresh viewer reads, Actions writes and viewer writes.
const CAPABILITIES: u64 = 256 | 512 | 1024 | 16_384 | 32_768;
const GITHUB_API: u64 = 65_536;

/// The names that the Swift host reports for its production helper, sorted.
const ENGINE_CAPABILITIES: [&str; 8] = [
    "actions",
    "dashboard",
    "lifecycle",
    "pullRequests",
    "readTransfers",
    "repositories",
    "rustGitHub",
    "scopedState",
];

pub(crate) type Reply = Result<(Option<Uuid>, Value), Value>;

pub(crate) enum Input {
    /// A scope, and how many session changes its caller had seen.
    Open {
        scope: u64,
        epoch: u64,
        /// The category of a dashboard scope.
        category: Option<&'static str>,
        repositories: bool,
        /// The pull request of a viewer scope.
        viewer: Option<Address>,
        diagnostics: bool,
        notifications: bool,
    },
    Close(u64),
    Submit {
        ticket: u64,
        /// Zero is the root.
        scope: u64,
        /// How many session changes the caller had seen.
        epoch: u64,
        authority: Option<Uuid>,
        command: Value,
    },
    Cancel(u64),
    Token(u64, Result<Token, CliFailure>),
    Http {
        account: u128,
        attempt: u64,
        result: Result<Response, TransportError>,
    },
    Shutdown,
}

pub(crate) enum Output {
    Reply(u64, Reply),
    /// The session is about to change. Every open scope expires.
    SessionChanging,
}

pub(crate) fn backend_failure(name: &str) -> Value {
    json!({"backend": {"_0": {name: {}}}})
}

/// Why a request changes the session.
#[derive(Clone, Copy)]
enum Kind {
    /// `connectGitHubCLI`.
    Connect,
    /// A `status` with no session, and the authority it expects.
    Status(Option<Uuid>),
}

struct Session {
    token: Token,
    login: String,
    authority: Uuid,
    scope: HostScope,
    dashboard: Dashboard,
    history: Arc<History>,
}

/// A token whose account GitHub has not confirmed yet.
struct Check {
    ticket: u64,
    kind: Kind,
    token: Token,
    scope: HostScope,
    request: u64,
}

struct Engine {
    config: Config,
    bridge: HostBridge,
    runtime: u128,
    /// How many session changes the caller has been told about.
    epoch: u64,
    /// Scopes opened in the current session.
    feeds: BTreeMap<u64, Feed>,
    /// The scheduler command in flight.
    query: Query,
    session: Option<Session>,
    check: Option<Check>,
    /// The viewer bind in progress: its token and the bridge's answer.
    binding: Option<(u64, Option<u32>)>,
    /// Session changes that still wait for `gh`, with their cancel flags.
    reading: BTreeMap<u64, (Kind, Arc<AtomicBool>)>,
    /// HTTP attempts in flight, by bridge token.
    attempts: BTreeMap<u64, Arc<AtomicBool>>,
    /// The byte limit of each log attempt in flight.
    log_legs: BTreeMap<u64, usize>,
    workers: Arc<AtomicUsize>,
    next_request: u64,
    input: Sender<Input>,
    output: Sender<Output>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct WakeOnDrop(Arc<dyn Fn() + Send + Sync>);

impl Drop for WakeOnDrop {
    fn drop(&mut self) {
        (self.0)();
    }
}

pub(crate) fn start(
    config: Config,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> (Sender<Input>, Receiver<Output>) {
    let (input, received) = mpsc::channel();
    let (output, delivered) = mpsc::channel();
    let sender = input.clone();
    std::thread::spawn(move || {
        // Dropped last, after `output` closes, so the caller learns that this thread has ended,
        // also by a panic.
        let _ended = WakeOnDrop(wake.clone());
        // The bridge is not `Send`, so this thread creates it.
        let runtime = Uuid::new_v4().as_u128();
        Engine {
            config,
            bridge: HostBridge::new(runtime, &crate::platform::Foundation),
            runtime,
            epoch: 0,
            feeds: BTreeMap::new(),
            query: None,
            session: None,
            check: None,
            binding: None,
            reading: BTreeMap::new(),
            attempts: BTreeMap::new(),
            log_legs: BTreeMap::new(),
            workers: Arc::default(),
            next_request: 0,
            input: sender,
            output,
            wake,
        }
        .run(received);
    });
    (input, delivered)
}

impl Engine {
    fn run(mut self, input: Receiver<Input>) {
        loop {
            let wake_ms = self.next_wake();
            let received = if wake_ms == 0 {
                input.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                let wait = wake_ms
                    .saturating_sub(self.config.clock.monotonic_ms())
                    .max(10);
                input.recv_timeout(Duration::from_millis(wait))
            };
            match received {
                Ok(Input::Open {
                    scope,
                    epoch,
                    category,
                    repositories,
                    viewer,
                    diagnostics,
                    notifications,
                }) => {
                    if epoch == self.epoch {
                        let mut feed = Feed::new(category, repositories, diagnostics);
                        feed.viewer = viewer;
                        feed.notifications = notifications;
                        self.feeds.insert(scope, feed);
                    }
                }
                Ok(Input::Close(scope)) => {
                    if let Some(session) = &mut self.session {
                        session.dashboard.patches.close(scope);
                    }
                    if let Some(binding) = self.feeds.remove(&scope).and_then(|feed| feed.binding) {
                        self.unbind(binding);
                    }
                }
                Ok(Input::Submit {
                    ticket,
                    scope,
                    epoch,
                    authority,
                    command,
                }) => {
                    // The scope is from a session that this engine has already left.
                    if scope != 0 && epoch != self.epoch {
                        self.reply(ticket, Err(backend_failure("staleGeneration")));
                    } else {
                        self.submit(ticket, scope, authority, &command);
                    }
                }
                Ok(Input::Cancel(ticket)) => self.cancel(ticket),
                Ok(Input::Token(ticket, token)) => self.token(ticket, token),
                Ok(Input::Http {
                    account,
                    attempt,
                    result,
                }) => self.http(account, attempt, result),
                Err(RecvTimeoutError::Timeout) => {
                    let due = self.bridge.wake_ms() != 0;
                    if let Some(scope) = self.scope().filter(|_| due) {
                        self.apply(scope, WAKE, 0, 0, &[], &[]);
                    }
                }
                Ok(Input::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            }
            self.flush();
        }
        // Every worker drops its token at its next check. A request that is blocked in `ureq`
        // keeps it until the transport timeout.
        let reading = self.reading.values().map(|(_, cancel)| cancel);
        for cancel in reading.chain(self.attempts.values()) {
            cancel.store(true, Ordering::Release);
        }
        if let Some(scope) = self.scope() {
            self.apply(scope, CLOSE, 0, 0, &[], &[]);
        }
    }

    fn scope(&self) -> Option<HostScope> {
        self.session
            .as_ref()
            .map(|session| session.scope)
            .or(self.check.as_ref().map(|check| check.scope))
    }

    fn reply(&self, ticket: u64, reply: Reply) {
        if self.output.send(Output::Reply(ticket, reply)).is_ok() {
            (self.wake)();
        }
    }

    fn fail(&self, ticket: u64, reason: &str) {
        self.reply(ticket, Err(backend_failure(reason)));
    }

    fn submit(&mut self, ticket: u64, scope: u64, authority: Option<Uuid>, command: &Value) {
        let root = scope == 0;
        let empty = |name| {
            command.get(name).is_some_and(|value| value == &json!({}))
                && command.as_object().is_some_and(|object| object.len() == 1)
        };
        if empty("connectGitHubCLI") {
            match root {
                true => self.read_token(ticket, Kind::Connect),
                false => self.reply(ticket, Err(backend_failure("invalidMessage"))),
            }
        } else if self.check.is_some() {
            self.reply(ticket, Err(backend_failure("unavailable")));
        } else if !empty("status") {
            self.dashboard_command(ticket, scope, authority, command);
        } else if root && self.session.is_none() {
            self.read_token(ticket, Kind::Status(authority));
        } else {
            let reply = self.ready(authority).and_then(|ready| match root {
                true => Ok(ready),
                false => Err(backend_failure("invalidMessage")),
            });
            self.reply(ticket, reply);
        }
    }

    fn cancel(&mut self, ticket: u64) {
        if let Some((_, cancel)) = self.reading.remove(&ticket) {
            cancel.store(true, Ordering::Release);
            self.reply(ticket, Err(backend_failure("cancelled")));
        } else if self
            .check
            .as_ref()
            .is_some_and(|check| check.ticket == ticket)
        {
            self.fail_check(backend_failure("cancelled"));
        } else {
            self.cancel_dashboard(ticket);
            self.cancel_settings(ticket);
            self.cancel_viewer(ticket);
        }
    }

    fn apply(
        &mut self,
        scope: HostScope,
        tag: u32,
        code: u32,
        token: u64,
        headers: &[u8],
        body: &[u8],
    ) -> u32 {
        let status = self.bridge.apply(HostCommand {
            scope,
            tag,
            code,
            token,
            instant_ms: self.config.clock.monotonic_ms(),
            unix_ms: self.config.clock.unix_ms(),
            headers,
            body,
        });
        // The bridge refuses a command while events are queued, and handling one can send a command.
        let events: Vec<_> = std::iter::from_fn(|| self.bridge.next()).collect();
        for event in events {
            self.event(scope, event);
        }
        status
    }

    fn event(&mut self, scope: HostScope, event: HostEvent) {
        match event.tag {
            START | LARGE_START | PATCH_START => self.start_attempt(scope, event),
            LOG_START => self.start_log(scope, event),
            WRITE_START => self.start_write(scope, event),
            VIEWER_WRITE_START => self.start_viewer_write(scope, event),
            ABORT => self.abort(event.token),
            TERMINAL => self.terminal(&event),
            _ => {}
        }
    }

    /// The end of the account check, a scheduler query or a read.
    fn terminal(&mut self, event: &HostEvent) {
        if let Some((token, answer)) = &mut self.query
            && *token == event.token
        {
            *answer = Some(match event.code {
                0 => Ok(event.bytes.clone()),
                code => Err(code),
            });
            return;
        }
        self.dashboard_terminal(event);
        self.settings_terminal(event);
        self.viewer_terminal(event);
        self.account_checked(event);
    }
}
