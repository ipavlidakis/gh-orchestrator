//! A fake `gh`, a loopback GitHub and a caller thread for the host.

#![allow(dead_code)] // Each test target uses a part of this.

pub mod golden;
#[cfg(unix)]
pub mod once;
pub mod scripted;

use gh_backend::{Backend, Message, ScopeId};
use gh_backend_host::{Config, Endpoint, GitHubCli, HostBackend, SystemClock, UreqTransport};
use gh_models::dashboard::Authority;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TOKEN: &str = "fixture-token";
pub const WAIT: Duration = Duration::from_secs(10);

#[cfg(unix)]
const FAKE_GH: &str = r#"#!/bin/sh
here=$(/usr/bin/dirname "$0")
echo "$* | $(/usr/bin/env | /usr/bin/sort | /usr/bin/tr '\n' ' ')" >> "$here/calls"
case $(/bin/cat "$here/mode") in
    ok) echo fixture-token ;;
    logged-out) echo "no oauth token found for github.com" >&2; exit 1 ;;
    outdated) echo 'unknown command "token" for "gh auth"' >&2; exit 1 ;;
    broken) echo 'something else' >&2; exit 1 ;;
    hang) exec /bin/sleep 30 ;;
    flood) exec /usr/bin/head -c 200000 /dev/zero ;;
    malformed) echo "two words" ;;
esac
"#;

#[cfg(windows)]
const FAKE_GH: &str = r#"@echo off
echo %*>>"%~dp0calls"
set /p mode=<"%~dp0mode"
if "%mode%"=="ok" (echo fixture-token& exit /b 0)
if "%mode%"=="logged-out" (echo no oauth token found for github.com 1>&2& exit /b 1)
if "%mode%"=="outdated" (echo unknown command "token" for "gh auth" 1>&2& exit /b 1)
if "%mode%"=="broken" (echo something else 1>&2& exit /b 1)
if "%mode%"=="hang" (%SystemRoot%\System32\ping.exe -n 31 127.0.0.1 >nul& exit /b 0)
if "%mode%"=="flood" (for /l %%i in (1,1,4000) do @echo 0123456789012345678901234567890123456789)
if "%mode%"=="malformed" (echo two words)
"#;

pub struct FakeGh {
    pub directory: PathBuf,
}

impl FakeGh {
    pub fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("gho-fake-gh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let gh = Self { directory };
        std::fs::write(
            gh.path(),
            FAKE_GH.replace('\n', if cfg!(windows) { "\r\n" } else { "\n" }),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(gh.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Linux refuses to run a file while a child of another test still holds it open for writing.
        // Once it has run, no new child can hold it. macOS also scans a new script on its first run.
        while std::process::Command::new(gh.path()).output().is_err() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(gh.directory.join("calls"));
        gh.mode("ok");
        gh
    }

    pub fn path(&self) -> PathBuf {
        self.directory
            .join(if cfg!(windows) { "gh.cmd" } else { "gh" })
    }

    pub fn mode(&self, mode: &str) {
        std::fs::write(self.directory.join("mode"), format!("{mode}\n")).unwrap();
    }

    pub fn calls(&self) -> Vec<String> {
        let calls = std::fs::read_to_string(self.directory.join("calls")).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }
}

impl Drop for FakeGh {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// What the loopback server does with the next request.
pub enum Answer {
    /// Only for a request whose lowercased head contains the text. These go first.
    At(&'static str, Box<Answer>),
    /// Waits for the test before the inner answer.
    Gated(Receiver<()>, Box<Answer>),
    Json(u16, Vec<u8>),
    /// A status, extra header lines that each end with CRLF, and a body.
    Headed(u16, String, Vec<u8>),
    Redirect(String),
    /// Waits for the test, then answers. Dropping the sender closes the connection.
    Hold(Receiver<Vec<u8>>),
}

/// A clock that a test can move forward.
#[derive(Default)]
pub struct Clocked {
    system: SystemClock,
    pub ahead_ms: std::sync::atomic::AtomicU64,
}

impl gh_backend_host::Clock for Clocked {
    fn monotonic_ms(&self) -> u64 {
        self.system.monotonic_ms() + self.ahead_ms.load(Ordering::SeqCst)
    }

    fn unix_ms(&self) -> u64 {
        self.system.unix_ms() + self.ahead_ms.load(Ordering::SeqCst)
    }
}

/// The reply as the Swift host words it.
pub fn wire(outcome: Outcome) -> Value {
    if !outcome.success {
        return outcome.value;
    }
    match outcome.authority {
        Some(authority) => json!({"authority": authority.to_string(), "reply": outcome.value}),
        None => json!({"reply": outcome.value}),
    }
}

/// The synthetic GraphQL reply of the loopback fixture, from the Swift dashboard corpus.
pub fn corpus(name: &str) -> Vec<u8> {
    let responses: Value = serde_json::from_str(include_str!(
        "../../../../GitHubCore/Tests/GitHubCoreTests/Fixtures/DashboardParity/responses.json"
    ))
    .unwrap();
    responses[name].to_string().into_bytes()
}

/// The quota headers that the fixture sends with a page.
pub fn quota(remaining: u32, reset_in: u64) -> String {
    let now = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap()
        .as_secs();
    format!(
        "x-ratelimit-resource: graphql\r\nx-ratelimit-limit: 5000\r\n\
         x-ratelimit-used: {}\r\nx-ratelimit-remaining: {remaining}\r\n\
         x-ratelimit-reset: {}\r\n",
        5000 - remaining,
        now + reset_in
    )
}

pub fn account(login: &str) -> Vec<u8> {
    format!(r#"{{"login":"{login}"}}"#).into_bytes()
}

pub struct Server {
    pub port: u16,
    answers: Arc<Mutex<Vec<Answer>>>,
    /// The head of each request, lowercased.
    pub requests: Receiver<String>,
    pub count: Arc<AtomicUsize>,
}

impl Server {
    pub fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let answers: Arc<Mutex<Vec<Answer>>> = Arc::default();
        let count: Arc<AtomicUsize> = Arc::default();
        let (heads, requests) = mpsc::channel();
        let (queued, served) = (answers.clone(), count.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (queued, served, heads) = (queued.clone(), served.clone(), heads.clone());
                std::thread::spawn(move || serve(stream, &queued, &served, &heads));
            }
        });
        Self {
            port,
            answers,
            requests,
            count,
        }
    }

    /// Queues one answer. Without one, the server returns the account `fixture`.
    pub fn answer(&self, answer: Answer) {
        self.answers.lock().unwrap().push(answer);
    }

    /// A queued answer that nothing asked for would let a golden case pass by accident.
    pub fn assert_all_used(&self) {
        let answers = self.answers.lock().unwrap();
        let at = |answer: &Answer| match answer {
            Answer::At(text, _) => *text,
            _ => "next",
        };
        let unused: Vec<_> = answers.iter().map(at).collect();
        assert!(unused.is_empty(), "unused answers: {unused:?}");
    }

    pub fn hold(&self) -> Sender<Vec<u8>> {
        let (release, held) = mpsc::channel();
        self.answer(Answer::Hold(held));
        release
    }

    pub fn arrived(&self) -> String {
        self.requests.recv_timeout(WAIT).expect("a request")
    }
}

fn serve(
    mut stream: TcpStream,
    answers: &Mutex<Vec<Answer>>,
    count: &AtomicUsize,
    heads: &Sender<String>,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line.to_ascii_lowercase());
    }
    // A close with unread data resets the connection, and the client loses the answer.
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .map_or(0, |length| length.trim().parse().unwrap());
    if reader.read_exact(&mut vec![0; length]).is_err() {
        return;
    }
    let answer = {
        let mut answers = answers.lock().unwrap();
        let routed = |answer: &Answer| matches!(answer, Answer::At(..));
        let at = answers
            .iter()
            .position(|answer| matches!(answer, Answer::At(text, _) if head.contains(text)))
            .or_else(|| answers.iter().position(|answer| !routed(answer)));
        at.map(|at| answers.remove(at))
    };
    count.fetch_add(1, Ordering::SeqCst);
    let _ = heads.send(head);
    let mut answer = answer.unwrap_or_else(|| Answer::Json(200, account("fixture")));
    if let Answer::Gated(released, next) = answer {
        if released.recv().is_err() {
            return;
        }
        answer = *next;
    }
    if let Answer::At(_, next) = answer {
        answer = *next;
    }
    let (status, extra, body) = match answer {
        Answer::At(..) | Answer::Gated(..) => return,
        Answer::Json(status, body) => (status, String::new(), body),
        Answer::Headed(status, headers, body) => (status, headers, body),
        Answer::Redirect(location) => (302, format!("location: {location}\r\n"), Vec::new()),
        Answer::Hold(held) => match held.recv() {
            Ok(body) => (200, String::new(), body),
            Err(_) => return,
        },
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n",
        body.len()
    );
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body));
}

/// One finished request, as the UI receives it.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub success: bool,
    pub authority: Option<uuid::Uuid>,
    /// The success reply or the failure wire value.
    pub value: Value,
}

pub type Slot = Rc<RefCell<Option<Outcome>>>;

pub struct Caller {
    pub host: HostBackend,
    wake: Receiver<()>,
}

impl Caller {
    pub fn new(server: &Server, gh: &FakeGh) -> Self {
        Self::with(
            server.port,
            gh.path(),
            Duration::from_secs(5),
            Duration::from_secs(5),
        )
    }

    pub fn with(port: u16, gh: PathBuf, gh_timeout: Duration, http_timeout: Duration) -> Self {
        Self::from_config(Config {
            endpoint: Endpoint::Loopback(port),
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(GitHubCli {
                executables: vec![gh],
                timeout: gh_timeout,
            }),
            transport: Arc::new(UreqTransport::new(http_timeout, http_timeout)),
        })
    }

    pub fn from_config(config: Config) -> Self {
        let (woken, wake) = mpsc::channel();
        let woken = Mutex::new(woken);
        let host = HostBackend::new(
            config,
            Arc::new(move || {
                let _ = woken.lock().unwrap().send(());
            }),
        );
        Self { host, wake }
    }

    pub fn submit(&mut self, name: &str) -> (gh_backend::Ticket, Slot) {
        self.submit_on(ScopeId::ROOT, None, name)
    }

    pub fn submit_on(
        &mut self,
        scope: ScopeId,
        authority: Option<uuid::Uuid>,
        name: &str,
    ) -> (gh_backend::Ticket, Slot) {
        self.send(scope, authority, json!({ name: {} }))
    }

    pub fn send(
        &mut self,
        scope: ScopeId,
        authority: Option<uuid::Uuid>,
        command: Value,
    ) -> (gh_backend::Ticket, Slot) {
        let slot = Slot::default();
        let filled = slot.clone();
        let authority = authority.map(|authority| Authority(authority.into_bytes()));
        let ticket = self.host.submit(
            scope,
            authority,
            command,
            Box::new(move |_, message, wire| {
                let outcome = match message {
                    Message::Success(success) => Outcome {
                        success: true,
                        authority: success.authority,
                        value: success.reply,
                    },
                    Message::Failure(_) => Outcome {
                        success: false,
                        authority: None,
                        value: wire.unwrap(),
                    },
                };
                assert!(
                    filled.borrow_mut().replace(outcome).is_none(),
                    "a second terminal reply"
                );
            }),
        );
        (ticket.expect("an accepted request"), slot)
    }

    /// Waits until the host has a finished request, and does not deliver it.
    pub fn woken(&self) {
        self.wake.recv_timeout(WAIT).expect("a finished request");
    }

    pub fn try_woken(&self) -> bool {
        self.wake.try_recv().is_ok()
    }

    /// Runs deliveries until `slot` is filled.
    pub fn wait(&self, slot: &Slot) -> Outcome {
        let deadline = Instant::now() + WAIT;
        loop {
            for delivery in self.host.deliveries() {
                delivery.run();
            }
            if let Some(outcome) = slot.borrow().clone() {
                return outcome;
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .expect("no reply in time");
            let _ = self.wake.recv_timeout(left);
        }
    }

    pub fn request(&mut self, name: &str) -> Outcome {
        let (_, slot) = self.submit(name);
        self.wait(&slot)
    }

    pub fn failure(&mut self, name: &str) -> Value {
        let outcome = self.request(name);
        assert!(!outcome.success, "{outcome:?}");
        outcome.value
    }
}
