//! One user action sends at most one change. These tools use the real HTTP transport against a
//! loopback server, in GitHub mode, and count each change that leaves the host.

use super::scripted::address;
use super::*;
use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_backend_host::{
    Config, Endpoint, GitHubCli, Request, Response, SystemClock, Transport, TransportError,
    UreqTransport,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use uuid::Uuid;

/// Longer than a test waits, so a held POST can end only for the reason under test.
pub const NEVER: Duration = Duration::from_secs(600);

/// Sends each request to the loopback server. It counts the changes and reports their ends.
struct Loopback {
    real: UreqTransport,
    port: u16,
    sent: Arc<AtomicUsize>,
    bodies: Bodies,
    ended: Sender<()>,
}

/// The body of each change, in the order they left.
type Bodies = Arc<std::sync::Mutex<Vec<Value>>>;

/// A rerun, a file comment, or a GraphQL mutation. Every other request only reads.
fn changes(request: &Request) -> bool {
    let mutation = b"{\"query\":\"mutation";
    let body = request.body.as_deref();
    let rest = |url: &str| url.contains("/rerun") || url.ends_with("/pulls/1/comments");
    body.is_some_and(|body| rest(&request.url) || body.starts_with(mutation))
}

impl Transport for Loopback {
    fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
        let path = request.url.strip_prefix("https://api.github.com").unwrap();
        let rewired = Request {
            url: format!("http://127.0.0.1:{}{path}", self.port),
            headers: request.headers.clone(),
            body: request.body.clone(),
            limit: request.limit,
            truncate: request.truncate,
        };
        let change = changes(request);
        if change {
            self.sent.fetch_add(1, Ordering::SeqCst);
            let body = request.body.as_deref().unwrap_or_default();
            let body = serde_json::from_slice(body).unwrap_or_default();
            self.bodies.lock().unwrap().push(body);
        }
        let mut result = self.real.send(&rewired, cancel);
        if change {
            if let Ok(response) = &mut result {
                echo(request, &mut response.body);
            }
            let _ = self.ended.send(());
        }
        result
    }
}

/// An answer that names `MUTATION_ID` gets the ID that the request chose.
fn echo(request: &Request, answer: &mut Vec<u8>) {
    let sent: Value =
        serde_json::from_slice(request.body.as_deref().unwrap_or_default()).unwrap_or_default();
    let variables = &sent["variables"];
    let token = variables["token"].as_str();
    if let Some(token) = token.or_else(|| variables["input"]["clientMutationId"].as_str()) {
        let text = String::from_utf8_lossy(answer).replace("MUTATION_ID", token);
        *answer = text.into_bytes();
    }
}

pub struct Run {
    pub caller: Caller,
    pub server: Server,
    pub authority: Uuid,
    sent: Arc<AtomicUsize>,
    pub bodies: Bodies,
    pub answered: Receiver<()>,
}

impl Run {
    pub fn new(gh: &FakeGh, timeout: Duration) -> Self {
        let server = Server::new();
        let sent = Arc::<AtomicUsize>::default();
        let bodies = Bodies::default();
        let (ended, answered) = mpsc::channel();
        let caller = Caller::from_config(Config {
            endpoint: Endpoint::GitHub,
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(GitHubCli {
                executables: vec![gh.path()],
                timeout: WAIT,
            }),
            transport: Arc::new(Loopback {
                real: UreqTransport::new(timeout, timeout),
                port: server.port,
                sent: sent.clone(),
                bodies: bodies.clone(),
                ended,
            }),
        });
        let mut run = Self {
            caller,
            server,
            authority: Uuid::nil(),
            sent,
            bodies,
            answered,
        };
        run.answer(json!({"login": "first"}));
        let (_, slot) = run.caller.submit("status");
        run.authority = run.caller.wait(&slot).authority.unwrap();
        run
    }

    pub fn answer(&self, body: Value) {
        self.server
            .answer(Answer::Json(200, body.to_string().into_bytes()));
    }

    pub fn viewer(&mut self) -> ScopeId {
        self.caller
            .host
            .open(Scope::PullRequest(address()))
            .unwrap()
    }

    pub fn start(&mut self, scope: ScopeId, command: Value) -> (gh_backend::Ticket, Slot) {
        self.caller.send(scope, Some(self.authority), command)
    }

    pub fn send(&mut self, scope: ScopeId, command: Value) -> Outcome {
        let (_, slot) = self.start(scope, command);
        self.caller.wait(&slot)
    }

    /// Forgets the requests that arrived before.
    pub fn quiet(&mut self) {
        while self.server.requests.try_recv().is_ok() {}
    }

    /// Waits for the reads before a change, then for the change itself.
    pub fn posted(&mut self, reads: usize) {
        for _ in 0..=reads {
            self.server.arrived();
        }
        assert_eq!(self.sent.load(Ordering::SeqCst), 1);
    }

    /// The changes that ever left the host, after a quiet moment for a late repeat.
    pub fn total(&mut self) -> usize {
        while self
            .server
            .requests
            .recv_timeout(Duration::from_millis(500))
            .is_ok()
        {}
        self.sent.load(Ordering::SeqCst)
    }

    /// GitHub answers a held change after its ticket ended.
    pub fn answer_late(&mut self, release: Sender<Vec<u8>>) {
        release.send(b"{}".to_vec()).unwrap();
        self.answered.recv_timeout(WAIT).expect("the late answer");
        // The worker hands its result to the engine after the transport returns.
        std::thread::sleep(Duration::from_millis(200));
        let (_, status) = self.caller.submit("status");
        self.caller.wait(&status);
    }
}

/// What ends the session or the scope of a waiting write.
#[derive(Clone, Copy, Debug)]
pub enum End {
    Account,
    Rejected,
    Close,
    /// A new dashboard configuration starts a new generation.
    Configure,
}

pub const ENDS: [End; 4] = [End::Account, End::Rejected, End::Close, End::Configure];

pub fn end(run: &mut Run, scope: ScopeId, how: End) {
    match how {
        End::Account => {
            run.answer(json!({"login": "second"}));
            let (_, connected) = run.caller.submit("connectGitHubCLI");
            let connected = run.caller.wait(&connected);
            assert!(connected.success, "{connected:?}");
        }
        End::Rejected => {
            run.server.answer(Answer::Json(
                401,
                br#"{"message":"Bad credentials"}"#.to_vec(),
            ));
            let read = run.send(scope, wire::request(&address(), "summary", json!({})));
            assert_eq!(read.value, json!({"backend": {"_0": {"signedOut": {}}}}));
        }
        End::Close => run.caller.host.close(scope),
        End::Configure => {
            let configure = json!({"configure": {"_0": {
                "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(),
                "notificationScope": Uuid::new_v4(), "retiredNotificationScopes": [],
                "configuration": {"category": "reviewRequested",
                    "repositories": [{"owner": "Fixture", "name": "project"}],
                    "notifications": [], "pageSize": 8, "interval": 60}
            }}});
            let configured = run.send(ScopeId::ROOT, configure);
            assert!(configured.success, "{configured:?}");
        }
    }
}

pub fn uncertain(command: Uuid) -> Value {
    json!({"backend": {"_0": {"uncertain": {"command": command}}}})
}
