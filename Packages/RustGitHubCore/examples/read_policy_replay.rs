//! Rust-only fixture executable driven by script/backend-parity/replay_rust.py.
//! Free-text fields use hex so the line protocol can carry arbitrary wire bytes.

use gh_rust_github_core::reads::*;
use std::cell::Cell;
use std::io::{self, BufRead, Write};
use std::rc::Rc;
use std::time::Duration;

struct VirtualClock(Rc<Cell<Duration>>);

impl Clock for VirtualClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

struct WireObserver {
    time: Rc<Cell<Duration>>,
    pending: Rc<Cell<Option<AttemptId>>>,
}

impl Transport for WireObserver {
    fn send(
        &mut self,
        attempt: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    ) {
        assert!(self.pending.replace(Some(attempt)).is_none());
        let scope = match scope.partition() {
            Partition::Authenticated => "authenticated",
            Partition::Anonymous => "publicAccess",
        };
        let origin = &request.origin;
        let port = origin
            .port()
            .map_or_else(String::new, |port| format!(":{port}"));
        let url = format!("{}://{}{port}", origin.scheme(), origin.host());
        let (header, value) = match validator {
            Some(Validator::Etag(value)) => ("if-none-match", hex(value.as_bytes())),
            Some(Validator::LastModified(value)) => ("if-modified-since", hex(value.as_bytes())),
            None => ("-", "-".to_owned()),
        };
        println!(
            "attempt\trust\t{}\t{scope}\t{}\t{}\t{}\t{header}\t{value}\t{}",
            self.time.get().as_millis(),
            request.kind.method(),
            hex(url.as_bytes()),
            hex(request.target.as_bytes()),
            request.body.as_deref().map_or_else(|| "-".to_owned(), hex),
        );
    }

    fn cancel(&mut self, attempt: AttemptId) {
        assert_eq!(self.pending.take(), Some(attempt));
    }
}

fn main() -> io::Result<()> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scheme, host, port, count, bytes, lifetime, retry] = arguments.as_slice() else {
        panic!("expected an origin and read policy");
    };
    let origin = Origin::new(scheme, host, number(port));
    let policy = ReadPolicy {
        maximum_cached_responses: count.parse().unwrap(),
        maximum_cached_bytes: bytes.parse().unwrap(),
        cache_lifetime: Duration::from_secs(lifetime.parse().unwrap()),
        maximum_retry_delay: number(retry).map(Duration::from_secs),
    };
    let time = Rc::new(Cell::new(Duration::ZERO));
    let pending = Rc::new(Cell::new(None));
    let mut core = ReadCoordinator::new(
        VirtualClock(Rc::clone(&time)),
        WireObserver {
            time: Rc::clone(&time),
            pending: Rc::clone(&pending),
        },
        policy,
    );
    core.install_credentials(CredentialScope {
        session: SessionIdentity(1),
        lease: LeaseId(1),
    })
    .unwrap();

    for line in io::stdin().lock().lines() {
        let line = line?;
        let fields: Vec<_> = line.split('\t').collect();
        let completed = match fields.as_slice() {
            ["step", at, partition, method, target, body, invalidate] => {
                assert!(pending.get().is_none());
                set_clock(&time, at);
                if *invalidate == "1" {
                    assert!(
                        core.invalidate_partition(Partition::Authenticated)
                            .is_empty()
                    );
                }
                let partition = match *partition {
                    "authenticated" => Partition::Authenticated,
                    "publicAccess" => Partition::Anonymous,
                    _ => panic!("unknown read partition"),
                };
                let (kind, operation) = match *method {
                    "GET" => (ReadKind::Rest, "fixtureUser"),
                    "POST" => (ReadKind::GraphQl, "fixtureViewer"),
                    _ => panic!("unknown read method"),
                };
                let request = ReadRequest::new(
                    origin.clone(),
                    from_text(target).unwrap(),
                    operation,
                    kind,
                    (*body != "-").then(|| from_hex(body)),
                );
                let scope = core.scope(partition).unwrap();
                println!("enter\trust\t{}", time.get().as_millis());
                if let Err(error) = core.subscribe(scope, request) {
                    emit_result(time.get(), Err(error));
                    io::stdout().flush()?;
                    continue;
                }
                Vec::new()
            }
            [
                "reply",
                status,
                body,
                etag,
                last_modified,
                cache_control,
                vary,
                limit,
                resource,
                retry_at,
            ] => {
                let status = status.parse().unwrap();
                let rate_limit = match *limit {
                    "-" => None,
                    kind => Some(RateLimit {
                        kind: match kind {
                            "primary" => LimitKind::Primary,
                            "secondary" => LimitKind::Secondary,
                            _ => panic!("unknown rate-limit classification"),
                        },
                        status,
                        resource: from_text(resource),
                        retry_at: Duration::from_millis(retry_at.parse().unwrap()),
                    }),
                };
                let response = Response {
                    status,
                    body: from_hex(body),
                    cache: CacheHeaders {
                        etag: from_text(etag),
                        last_modified: from_text(last_modified),
                        cache_control: from_text(cache_control),
                        vary: from_text(vary),
                    },
                    rate_limit,
                };
                core.complete(
                    pending.take().expect("reply requires a wire attempt"),
                    Ok(response),
                )
            }
            ["wake", at] => {
                set_clock(&time, at);
                core.wake_retries()
            }
            _ => panic!("unknown fixture command"),
        };
        if let [completion] = completed.as_slice() {
            assert!(pending.get().is_none());
            emit_result(
                time.get(),
                completion.result.as_deref().map_err(Clone::clone),
            );
        } else {
            assert!(completed.is_empty());
            if pending.get().is_none() {
                let deadline = core.next_retry_at().expect("pending read requires a timer");
                println!("sleep\t{}", deadline.as_millis());
            }
        }
        io::stdout().flush()?;
    }
    assert!(pending.get().is_none() && core.next_retry_at().is_none());
    Ok(())
}

fn emit_result(now: Duration, result: Result<&[u8], ReadError>) {
    let outcome = match result {
        Ok(body) => format!("ok\t{}", hex(body)),
        Err(ReadError::UnmatchedNotModified) => "invalidResponse".to_owned(),
        Err(ReadError::HttpStatus(status)) => format!("httpFailure\t{status}"),
        Err(ReadError::Cancelled) => "cancelled".to_owned(),
        Err(ReadError::Transport(_)) => "transportFailure".to_owned(),
        Err(ReadError::RateLimited(limit)) => {
            let kind = match limit.kind {
                LimitKind::Primary => "primary",
                LimitKind::Secondary => "secondary",
            };
            let resource = limit
                .resource
                .map_or_else(|| "-".to_owned(), |value| hex(value.as_bytes()));
            format!(
                "rateLimited\t{kind}\t{}\t{resource}\t{}",
                limit.status,
                limit.retry_at.as_millis()
            )
        }
    };
    println!("result\trust\t{}\t{outcome}", now.as_millis());
}

fn set_clock(clock: &Cell<Duration>, now: &str) {
    let now = Duration::from_millis(now.parse().unwrap());
    assert!(now >= clock.get());
    clock.set(now);
}

fn number<T: std::str::FromStr>(field: &str) -> Option<T> {
    (field != "-").then(|| field.parse().ok().expect("expected a number"))
}

fn from_text(field: &str) -> Option<String> {
    (field != "-").then(|| String::from_utf8(from_hex(field)).unwrap())
}

fn from_hex(field: &str) -> Vec<u8> {
    assert_eq!(field.len() % 2, 0);
    (0..field.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&field[index..index + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        encoded.push(DIGITS[usize::from(byte >> 4)] as char);
        encoded.push(DIGITS[usize::from(byte & 15)] as char);
    }
    encoded
}
