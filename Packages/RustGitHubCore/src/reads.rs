//! Shared policy for REST reads and GraphQL queries.

mod cache;
mod coordinator;
mod throttle;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

pub use coordinator::ReadCoordinator;

/// Credential partition for in-flight work, caching, and throttle admission.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Partition {
    Authenticated,
    Anonymous,
}

/// A host-issued cache identity, unique for each distinct credential lifetime.
///
/// Generate this independently of credential material. Keep it stable across
/// reconnects with equivalent credentials and issue a fresh identity for
/// replacement, even if the new credential has the same login.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionIdentity(pub u128);

/// A fresh host-issued identifier per credential lease, independent of the secret.
/// The transport resolves it privately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LeaseId(pub u128);

/// The cache identity and active transport lease for the installed credential.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CredentialScope {
    pub session: SessionIdentity,
    pub lease: LeaseId,
}

/// An installation the coordinator cannot activate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallationError {
    /// The detached lease can no longer admit work.
    DetachedLease,
    /// The host must provision a fresh session identity after rejection.
    RejectedSession,
}

/// A scope pinned by a workflow. Use it with its issuing coordinator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadScope {
    partition: Partition,
    generation: u64,
    lease: Option<LeaseId>,
}

impl ReadScope {
    /// Returns the request's credential partition.
    pub fn partition(self) -> Partition {
        self.partition
    }

    /// Returns the opaque lease for the transport to resolve, if authenticated.
    pub fn lease(self) -> Option<LeaseId> {
        self.lease
    }
}

/// The scheme, host, and explicit port used by the configured transport endpoint.
#[derive(Clone, Eq, Hash, PartialEq)]
pub struct Origin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl Origin {
    /// Takes parsed endpoint components and normalizes scheme and host casing.
    pub fn new(scheme: &str, host: &str, port: Option<u16>) -> Self {
        Self {
            scheme: scheme.to_ascii_lowercase(),
            host: host.to_ascii_lowercase(),
            port,
        }
    }

    /// Returns the normalized URL scheme.
    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    /// Returns the normalized host.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Returns the explicitly configured port, if any.
    pub fn port(&self) -> Option<u16> {
        self.port
    }
}

/// The kind of read determines its HTTP method and primary throttle bucket.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ReadKind {
    Rest,
    GraphQl,
}

impl ReadKind {
    /// Returns the wire method for this read kind.
    pub fn method(self) -> &'static str {
        match self {
            Self::Rest => "GET",
            Self::GraphQl => "POST",
        }
    }
}

/// The response limit for reads of up to 100 complete GitHub objects.
pub const LARGE_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
/// The response limit for one page of up to 100 file patches.
pub const PATCH_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

/// Credential-free inputs to a feature read and its exact representation key.
///
/// Pass a parsed origin and the exact encoded path and query in `target`.
/// GraphQL bodies must contain queries. Keep credentials out of targets,
/// headers, operation names, and bodies. Resolve authentication in the transport.
#[derive(Clone, Eq, Hash, PartialEq)]
pub struct ReadRequest {
    pub origin: Origin,
    pub target: String,
    pub operation: String,
    pub kind: ReadKind,
    pub body: Option<Vec<u8>>,
    headers: BTreeMap<String, String>,
    maximum_response_bytes: Option<usize>,
}

impl ReadRequest {
    /// Creates a request using the supplied wire inputs.
    pub fn new(
        origin: Origin,
        target: impl Into<String>,
        operation: impl Into<String>,
        kind: ReadKind,
        body: Option<Vec<u8>>,
    ) -> Self {
        Self {
            origin,
            target: target.into(),
            operation: operation.into(),
            kind,
            body,
            headers: BTreeMap::new(),
            maximum_response_bytes: None,
        }
    }

    /// Sets a representation header using its case-insensitive name.
    /// Authorization, proxy authorization, and cookie fields are discarded.
    pub fn with_header(mut self, name: &str, value: impl Into<String>) -> Self {
        let name = name.to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "authorization" | "proxy-authorization" | "cookie"
        ) {
            self.headers.insert(name, value.into());
        }
        self
    }

    /// Replaces the transport's ordinary response limit for this read. The limit is
    /// part of the read's identity, so reads with different limits share no response.
    pub fn with_maximum_response_bytes(mut self, bytes: usize) -> Self {
        self.maximum_response_bytes = Some(bytes);
        self
    }

    /// Returns the response limit, or `None` for the transport's ordinary limit.
    pub fn maximum_response_bytes(&self) -> Option<usize> {
        self.maximum_response_bytes
    }

    /// Returns normalized representation headers.
    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }
}

/// The conditional header to apply to an outgoing REST read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Validator {
    Etag(String),
    LastModified(String),
}

/// Normalized cache metadata supplied with a decoded wire response.
#[derive(Default)]
pub struct CacheHeaders {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub cache_control: Option<String>,
    pub vary: Option<String>,
}

/// Rate-limit classification after inspecting a wire response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LimitKind {
    Primary,
    Secondary,
}

/// A typed GitHub throttle. Deadlines use the injected clock's time domain.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RateLimit {
    pub kind: LimitKind,
    pub status: u16,
    pub resource: Option<String>,
    pub retry_at: Duration,
}

/// A wire read response with typed metadata from the transport adapter.
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
    pub cache: CacheHeaders,
    pub rate_limit: Option<RateLimit>,
}

/// The transport ended the attempt without a response.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransportFailure;

/// The outcome of a read that could not return a representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadError {
    Cancelled,
    RateLimited(RateLimit),
    UnmatchedNotModified,
    HttpStatus(u16),
    Transport(TransportFailure),
}

/// An opaque transport attempt. An automatic retry has a distinct attempt ID.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct AttemptId {
    flight: u64,
    retry: bool,
}

/// An opaque subscriber ID owned by a single read caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Subscription {
    flight: u64,
    id: u64,
}

/// The resolved outcome for one subscriber.
pub struct Completion {
    pub subscription: Subscription,
    pub scope: ReadScope,
    pub result: Result<Arc<[u8]>, ReadError>,
}

/// The host-driven transport. Enqueue work on `send` and report back through
/// [ReadCoordinator::complete]. Apply the validator as a header override,
/// resolve authentication by lease, and bypass ambient HTTP caches and cookies.
pub trait Transport {
    /// Starts one wire attempt. Read inputs and lease IDs can be observed here.
    fn send(
        &mut self,
        attempt: AttemptId,
        scope: ReadScope,
        request: &ReadRequest,
        validator: Option<&Validator>,
    );

    /// Cancels pending transport work. A late completion is safe to report.
    fn cancel(&mut self, attempt: AttemptId);
}

/// Supplies time on the same timeline as typed response deadlines.
pub trait Clock {
    /// Returns the current time on the adapter's timeline.
    fn now(&self) -> Duration;
}

/// Bounds REST response retention and optional one-shot read recovery.
#[derive(Clone, Copy)]
pub struct ReadPolicy {
    pub maximum_cached_responses: usize,
    pub maximum_cached_bytes: usize,
    pub cache_lifetime: Duration,
    pub maximum_retry_delay: Option<Duration>,
}

impl ReadPolicy {
    /// Matches the Swift client's ordinary read policy.
    pub const STANDARD: Self = Self {
        maximum_cached_responses: 64,
        maximum_cached_bytes: 4 * 1024 * 1024,
        cache_lifetime: Duration::from_secs(600),
        maximum_retry_delay: Some(Duration::from_secs(2)),
    };

    /// Shares in-flight reads without retaining bodies or retrying them.
    pub const SHARING_ONLY: Self = Self {
        maximum_cached_responses: 0,
        maximum_cached_bytes: 0,
        cache_lifetime: Duration::ZERO,
        maximum_retry_delay: None,
    };
}
