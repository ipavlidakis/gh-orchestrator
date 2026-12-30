//! The worker threads and the HTTP attempts that the bridge starts.

use super::actions::WRITE_HTTP;
use super::viewer_writes::VIEWER_HTTP;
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

    /// Only this thread starts workers, so a free slot stays free until it uses it.
    pub(super) fn has_worker(&self) -> bool {
        self.workers.load(Ordering::Acquire) < MAX_WORKERS
    }

    pub(super) fn start_attempt(&mut self, scope: HostScope, event: HostEvent) {
        let cancel = Arc::new(AtomicBool::new(false));
        let attempt = event.token;
        let account = scope.account;
        let request = self
            .token_in_use()
            .and_then(|token| request(self.config.endpoint, token, &event));
        if !self.send(account, attempt, cancel, request) {
            // Delivered through the queue, so the bridge is never re-entered from here.
            let _ = self.input.send(Input::Http {
                account,
                attempt,
                result: Err(TransportError::Failed),
            });
        }
    }

    pub(super) fn token_in_use(&self) -> Option<&Token> {
        self.check
            .as_ref()
            .map(|check| &check.token)
            .or(self.session.as_ref().map(|session| &session.token))
    }

    /// Records the attempt. False means that no worker sends it.
    pub(super) fn send(
        &mut self,
        account: u128,
        attempt: u64,
        cancel: Arc<AtomicBool>,
        request: Option<Request>,
    ) -> bool {
        let (transport, flag) = (self.config.transport.clone(), cancel.clone());
        // As the Swift host, the account check is not recorded.
        let session = self.session.as_ref().filter(|_| self.check.is_none());
        let history = session.map(|session| session.history.clone());
        let clock = self.config.clock.clone();
        let started = request.is_some_and(|request| {
            // Only the API gets the token. The address of a log download is a storage secret,
            // so it is not recorded.
            let mut headers = request.headers.iter();
            let history = history.filter(|_| headers.any(|(name, _)| *name == "authorization"));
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
        started
    }

    pub(super) fn abort(&mut self, attempt: u64) {
        self.log_legs.remove(&attempt);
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
        // The API leg of a log has no body limit. The storage service answers its own requests, so
        // its reply never ends the session.
        if let Some(limit) = self.log_legs.remove(&attempt) {
            let rejected = limit == 0 && matches!(&result, Ok(response) if response.status == 401);
            if rejected {
                self.sign_out_waiting();
            }
            self.log_response(scope, attempt, limit, result);
            if rejected {
                self.end_session();
            }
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
        // The bridge drops a rejected account's work, so its waiting requests end first. A write
        // that was rejected itself gets the bridge's answer before that.
        let rejected = code == 401 && self.check.is_none();
        let own_write = attempt >> 62 != 0;
        if rejected && !own_write {
            self.sign_out_waiting();
        }
        // The top two bits mark the direct requests: of a viewer write, or of an Actions write.
        let tag = match attempt >> 62 {
            0 => HTTP,
            1 => VIEWER_HTTP,
            _ => WRITE_HTTP,
        };
        if self.apply(scope, tag, code, attempt, &headers, &body) != 0 {
            // The bridge refused this response, for example an informational status.
            self.apply(scope, tag, 0, attempt, &[], &[]);
        }
        if rejected {
            if own_write {
                self.sign_out_waiting();
            }
            self.end_session();
        }
    }

    fn sign_out_waiting(&mut self) {
        self.end_writes();
        if let Some(session) = &mut self.session {
            for ticket in session.dashboard.drain() {
                self.fail(ticket, "signedOut");
            }
        }
    }
}

/// The HTTP request of one START event. Its payload is the target, then a validator or a body.
fn request(endpoint: Endpoint, token: &Token, event: &HostEvent) -> Option<Request> {
    let split = usize::try_from(event.value).ok()?;
    let (target, payload) = event.bytes.split_at_checked(split)?;
    let url = api_url(endpoint, std::str::from_utf8(target).ok()?)?;
    let mut headers = api_headers(token);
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
        url,
        headers,
        body,
        limit,
        truncate: false,
    })
}

/// The URL of one API path. Anything else could send the token elsewhere.
pub(super) fn api_url(endpoint: Endpoint, target: &str) -> Option<String> {
    let safe = target.starts_with('/')
        && !target.starts_with("//")
        && target
            .bytes()
            .all(|byte| (33..=126).contains(&byte) && byte != b'#' && byte != b'\\');
    let base = match endpoint {
        Endpoint::GitHub => "https://api.github.com".to_owned(),
        Endpoint::Loopback(port) => format!("http://127.0.0.1:{port}"),
    };
    safe.then(|| base + target)
}

pub(super) fn api_headers(token: &Token) -> Vec<(&'static str, String)> {
    vec![
        ("accept", "application/vnd.github+json".to_owned()),
        ("x-github-api-version", "2022-11-28".to_owned()),
        ("authorization", token.authorization()),
    ]
}
