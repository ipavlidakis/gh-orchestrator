//! The recent GitHub requests of one session, for Diagnostics. It follows the records of the Swift
//! host: the host and path without the query, and no header, body or variable.

use crate::Clock;
use crate::dashboard::date;
use crate::transport::{Request, Response, Transport, TransportError};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

/// As `GitHubRequestLogModel.maximumRecordCount`.
const LIMIT: usize = 100;

/// The records, newest first, and how many were ever added.
#[derive(Default)]
pub(crate) struct History(Mutex<(u64, VecDeque<Value>)>);

impl History {
    /// Sends `request` and records its outcome, unless it was cancelled.
    pub(crate) fn send(
        &self,
        transport: &Arc<dyn Transport>,
        clock: &Arc<dyn Clock>,
        request: &Request,
        cancel: &AtomicBool,
    ) -> Result<Response, TransportError> {
        let started = clock.monotonic_ms();
        let result = transport.send(request, cancel);
        if !matches!(result, Err(TransportError::Cancelled)) {
            let elapsed = clock.monotonic_ms().saturating_sub(started);
            self.add(record(request, &result, clock.unix_ms(), elapsed));
        }
        result
    }

    fn add(&self, mut record: Value) {
        let mut history = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        history.0 += 1;
        record["id"] = json!(uuid::Uuid::new_v4());
        history.1.push_front(record);
        history.1.truncate(LIMIT);
    }

    pub(crate) fn snapshot(&self) -> (u64, Vec<Value>) {
        let history = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (history.0, history.1.iter().cloned().collect())
    }
}

fn record(
    request: &Request,
    result: &Result<Response, TransportError>,
    unix_ms: u64,
    elapsed_ms: u64,
) -> Value {
    let endpoint = endpoint(&request.url);
    let body = request.body.as_deref();
    let attoseconds = u128::from(elapsed_ms) * 1_000_000_000_000_000;
    let mut record = json!({
        "timestamp": date(unix_ms as f64 / 1000.),
        "method": if body.is_some() { "POST" } else { "GET" },
        "endpoint": endpoint,
        "duration": [(attoseconds >> 64) as u64, attoseconds as u64],
    });
    if let Some(operation) = body.and_then(operation) {
        record["operation"] = json!(operation);
    }
    let error = match result {
        Ok(response) => {
            record["status"] = json!(response.status);
            record["responseBytes"] = json!(response.body.len());
            if let Some(limit) = rate_limit(&response.headers) {
                record["rateLimit"] = limit;
            }
            let graphql = (200..300).contains(&response.status) && endpoint.ends_with("/graphql");
            graphql.then(|| graphql_error(&response.body)).flatten()
        }
        Err(TransportError::Overflow) => Some("GitHub response exceeded the size limit."),
        Err(_) => Some("GitHub transport failed."),
    };
    if let Some(error) = error {
        record["errorMessage"] = json!(error);
    }
    record
}

/// The host, without a port, and the path.
fn endpoint(url: &str) -> String {
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let (host, path) = url.split_at(url.find('/').unwrap_or(url.len()));
    let host = host.rsplit('@').next().unwrap_or_default();
    format!("{}{path}", host.split(':').next().unwrap_or_default())
}

/// The name of the GraphQL operation. Nothing else of the body is kept.
fn operation(body: &[u8]) -> Option<String> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let mut words = body["query"].as_str()?.split_whitespace();
    words.find(|word| matches!(*word, "query" | "mutation"))?;
    let name: String = words
        .next()?
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(81)
        .collect();
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        .then_some(name)
}

fn graphql_error(body: &[u8]) -> Option<&'static str> {
    const INVALID: &str = "GitHub returned an invalid GraphQL response.";
    let Ok(Value::Object(envelope)) = serde_json::from_slice(body) else {
        return Some(INVALID);
    };
    match envelope.get("errors") {
        None | Some(Value::Null) => None,
        Some(Value::Array(errors)) if errors.is_empty() => None,
        Some(Value::Array(_)) => Some("GitHub GraphQL request failed."),
        Some(_) => Some(INVALID),
    }
}

/// `GitHubRateLimitStatus`, from a response that has all of its counters.
fn rate_limit(headers: &str) -> Option<Value> {
    let field = |name: &str| {
        headers
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    };
    let number = |name| field(name)?.trim().parse::<u32>().ok();
    Some(json!({
        "limit": number("x-ratelimit-limit")?,
        "remaining": number("x-ratelimit-remaining")?,
        "used": number("x-ratelimit-used")?,
        "resetDate": date(f64::from(number("x-ratelimit-reset")?)),
        "resource": field("x-ratelimit-resource").map_or("unknown", str::trim),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_records_and_no_query() {
        let history = History::default();
        for number in 0..LIMIT + 1 {
            history.add(json!({ "number": number }));
        }
        let (revision, records) = history.snapshot();
        assert_eq!((revision, records.len()), (101, LIMIT));
        assert_eq!(records[0]["number"], 100);
        assert_eq!(
            endpoint("https://user:secret@api.github.com:443/repos/a/b?q=secret#secret"),
            "api.github.com/repos/a/b"
        );
        let body = br#"{"query":"query Page($q: String!) { a }","variables":{"q":"secret"}}"#;
        assert_eq!(operation(body).as_deref(), Some("Page"));
        assert_eq!(operation(br#"{"query":"query($q: String!) { a }"}"#), None);
    }
}
