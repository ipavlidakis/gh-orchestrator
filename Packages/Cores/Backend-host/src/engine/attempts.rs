//! The worker threads and the HTTP attempts that the bridge starts.

use super::{Engine, HTTP, Input, LARGE_START, MAX_WORKERS, PATCH_START};
use crate::Endpoint;
use crate::credentials::Token;
use crate::transport::{Request, Response, TransportError};
use gh_rust_backend_bridge::host::{HostEvent, HostScope};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;

impl Engine {
    /// Starts one worker thread, unless `MAX_WORKERS` are still running. `panicked` is its result
    /// if `work` does not return, so every request still ends.
    pub(super) fn spawn(
        &self,
        panicked: Input,
        work: impl FnOnce() -> Input + Send + 'static,
    ) -> bool {
        /// Frees the slot before the result arrives, also during a panic.
        struct Report {
            workers: Arc<AtomicUsize>,
            input: Sender<Input>,
            result: Option<Input>,
        }
        impl Drop for Report {
            fn drop(&mut self) {
                self.workers.fetch_sub(1, Ordering::AcqRel);
                if let Some(result) = self.result.take() {
                    let _ = self.input.send(result);
                }
            }
        }
        if self.workers.fetch_add(1, Ordering::AcqRel) >= MAX_WORKERS {
            self.workers.fetch_sub(1, Ordering::AcqRel);
            return false;
        }
        let report = Report {
            workers: self.workers.clone(),
            input: self.input.clone(),
            result: Some(panicked),
        };
        std::thread::spawn(move || {
            // The closure has to own all of `report`, not only the field that it sets.
            let mut report = report;
            report.result = Some(work());
        });
        true
    }

    pub(super) fn start_attempt(&mut self, scope: HostScope, event: HostEvent) {
        let cancel = Arc::new(AtomicBool::new(false));
        let attempt = event.token;
        let account = scope.account;
        let request = self
            .check
            .as_ref()
            .map(|check| &check.token)
            .or(self.session.as_ref().map(|session| &session.token))
            .and_then(|token| request(self.config.endpoint, token, &event));
        // As the Swift host, the account check is not recorded.
        let history = self.check.is_none().then_some(self.session.as_ref());
        let history = history.flatten().map(|session| session.history.clone());
        let clock = self.config.clock.clone();
        let (transport, flag, input) = (
            self.config.transport.clone(),
            cancel.clone(),
            self.input.clone(),
        );
        let started = request.is_some_and(|request| {
            let panicked = Input::Http {
                account,
                attempt,
                result: Err(TransportError::Failed),
            };
            self.spawn(panicked, move || Input::Http {
                account,
                attempt,
                result: match history {
                    Some(history) => history.send(&transport, &clock, &request, &flag),
                    None => transport.send(&request, &flag),
                },
            })
        });
        self.attempts.insert(attempt, cancel);
        if !started {
            // Delivered through the queue, so the bridge is never re-entered from here.
            let _ = input.send(Input::Http {
                account,
                attempt,
                result: Err(TransportError::Failed),
            });
        }
    }

    pub(super) fn abort(&mut self, attempt: u64) {
        if let Some(cancel) = self.attempts.remove(&attempt) {
            cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn http(
        &mut self,
        account: u128,
        attempt: u64,
        result: Result<Response, TransportError>,
    ) {
        // A reply for a retired or replaced session ends here.
        let Some(scope) = self.scope().filter(|scope| scope.account == account) else {
            return;
        };
        if self.attempts.remove(&attempt).is_none() {
            return;
        }
        let (code, headers, body) = match result {
            Ok(response) => (
                u32::from(response.status),
                response.headers.into_bytes(),
                response.body,
            ),
            Err(TransportError::Overflow) => (1, Vec::new(), Vec::new()),
            Err(_) => (0, Vec::new(), Vec::new()),
        };
        // The bridge drops a rejected account's work, so its waiting requests end first.
        let rejected = code == 401 && self.check.is_none();
        if rejected && let Some(session) = &mut self.session {
            for ticket in session.dashboard.drain() {
                self.fail(ticket, "signedOut");
            }
        }
        if self.apply(scope, HTTP, code, attempt, &headers, &body) != 0 {
            // The bridge refused this response, for example an informational status.
            self.apply(scope, HTTP, 0, attempt, &[], &[]);
        }
        if rejected {
            self.end_session();
        }
    }
}

/// The HTTP request of one START event. Its payload is the target, then a validator or a body.
fn request(endpoint: Endpoint, token: &Token, event: &HostEvent) -> Option<Request> {
    let split = usize::try_from(event.value).ok()?;
    let (target, payload) = event.bytes.split_at_checked(split)?;
    let target = std::str::from_utf8(target).ok()?;
    let safe = target.starts_with('/')
        && !target.starts_with("//")
        && target
            .bytes()
            .all(|byte| (33..=126).contains(&byte) && byte != b'#' && byte != b'\\');
    if !safe {
        return None;
    }
    let base = match endpoint {
        Endpoint::GitHub => "https://api.github.com".to_owned(),
        Endpoint::Loopback(port) => format!("http://127.0.0.1:{port}"),
    };
    let mut headers = vec![
        ("accept", "application/vnd.github+json".to_owned()),
        ("x-github-api-version", "2022-11-28".to_owned()),
        ("authorization", token.authorization()),
    ];
    let mut body = None;
    match event.code {
        0 if payload.is_empty() => {}
        1 => headers.push(("if-none-match", String::from_utf8(payload.to_vec()).ok()?)),
        2 => headers.push((
            "if-modified-since",
            String::from_utf8(payload.to_vec()).ok()?,
        )),
        3 | 4 if !payload.is_empty() => {
            headers.push(("content-type", "application/json".to_owned()));
            body = Some(payload.to_vec());
        }
        _ => return None,
    }
    let limit = match event.tag {
        LARGE_START => 4 * 1024 * 1024,
        PATCH_START => 8 * 1024 * 1024,
        _ => 256 * 1024,
    };
    Some(Request {
        url: base + target,
        headers,
        body,
        limit,
    })
}
