use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Total size of the encoded response headers, as `GH_BRIDGE_MAX_HEADERS`.
const MAX_HEADERS: usize = 32 * 1024;
const MAX_HEADER_FIELDS: usize = 64;

/// One request. It carries the authorization header, so it has no `Debug`.
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    /// `Some` makes the request a POST.
    pub body: Option<Vec<u8>>,
    /// The largest response body in bytes.
    pub limit: usize,
    /// A longer body is not an error: the response has its first `limit + 1` bytes.
    pub truncate: bool,
}

pub struct Response {
    pub status: u16,
    /// `name:value` lines with lowercase names.
    pub headers: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportError {
    /// No complete response: connection, TLS, protocol or timeout.
    Failed,
    /// The headers or the body exceed their bound.
    Overflow,
    Cancelled,
}

pub trait Transport: Send + Sync {
    /// Blocks until the response is complete. It does not follow redirects. `cancel` can turn
    /// true at any time.
    fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError>;
}

/// HTTP with `ureq` and `rustls`: no redirects, cookies, cache or proxy.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new(Duration::from_secs(5), Duration::from_secs(12))
    }
}

impl UreqTransport {
    /// `ureq` cannot abort a blocked socket, so `total` also bounds how long a cancelled
    /// request holds its thread and token.
    pub fn new(connect: Duration, total: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent("GHOrchestrator")
            .timeout_connect(Some(connect))
            .timeout_global(Some(total))
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl Transport for UreqTransport {
    fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
        let check = || match cancel.load(Ordering::Acquire) {
            true => Err(TransportError::Cancelled),
            false => Ok(()),
        };
        check()?;
        let response = match &request.body {
            Some(body) => {
                let mut builder = self.agent.post(&request.url);
                for (name, value) in &request.headers {
                    builder = builder.header(*name, value);
                }
                builder.send(&body[..])
            }
            None => {
                let mut builder = self.agent.get(&request.url);
                for (name, value) in &request.headers {
                    builder = builder.header(*name, value);
                }
                builder.call()
            }
        };
        check()?;
        let mut response = response.map_err(|_| TransportError::Failed)?;
        let status = response.status().as_u16();
        let headers = encode(response.headers())?;
        let mut reader = response.body_mut().as_reader();
        let (mut body, mut chunk) = (Vec::new(), [0; 16 * 1024]);
        loop {
            check()?;
            let count = reader
                .read(&mut chunk)
                .map_err(|_| TransportError::Failed)?;
            if count == 0 {
                break;
            }
            if count > request.limit - body.len() {
                if !request.truncate {
                    return Err(TransportError::Overflow);
                }
                body.extend_from_slice(&chunk[..request.limit + 1 - body.len()]);
                break;
            }
            body.extend_from_slice(&chunk[..count]);
        }
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

/// Repeated fields are joined, as Foundation does for the Swift host.
fn encode(headers: &ureq::http::HeaderMap) -> Result<String, TransportError> {
    let mut encoded = String::new();
    if headers.keys_len() > MAX_HEADER_FIELDS {
        return Err(TransportError::Overflow);
    }
    for name in headers.keys() {
        let mut values = Vec::new();
        for value in headers.get_all(name) {
            values.push(value.to_str().map_err(|_| TransportError::Overflow)?);
        }
        let line = format!("{name}:{}\n", values.join(", "));
        if line.len() > MAX_HEADERS - encoded.len() {
            return Err(TransportError::Overflow);
        }
        encoded.push_str(&line);
    }
    Ok(encoded)
}
