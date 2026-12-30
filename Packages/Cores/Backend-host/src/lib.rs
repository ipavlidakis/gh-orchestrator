#![forbid(unsafe_code)]

//! In-process backend host. It replaces the Swift layer between the UI and the Rust GitHub logic.
//!
//! [`HostBackend`] lives on the caller's event thread. An engine thread owns the bridge and the
//! session. Blocking `gh` and HTTP work runs on short-lived threads.

mod credentials;
mod dashboard;
mod digest;
mod engine;
mod history;
mod host;
mod pictures;
mod platform;
mod releases;
mod settings;
mod transport;
mod viewer;

pub use credentials::{CliFailure, Credentials, GitHubCli, Token};
pub use digest::path_digest;
pub use host::{Delivery, HostBackend};
pub use pictures::PublicPictures;
pub use releases::PublicReleases;
pub use transport::{Request, Response, Transport, TransportError, UreqTransport};

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Where requests go. A loopback port serves fixtures.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    GitHub,
    Loopback(u16),
}

pub trait Clock: Send + Sync {
    /// Milliseconds since a fixed instant. It never goes back.
    fn monotonic_ms(&self) -> u64;
    fn unix_ms(&self) -> u64;
}

pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn monotonic_ms(&self) -> u64 {
        u64::try_from(self.0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn unix_ms(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        u64::try_from(now.as_millis()).unwrap_or(u64::MAX)
    }
}

/// Everything the host takes from its surroundings.
pub struct Config {
    pub endpoint: Endpoint,
    pub clock: Arc<dyn Clock>,
    pub credentials: Arc<dyn Credentials>,
    pub transport: Arc<dyn Transport>,
}

impl Config {
    /// api.github.com, the installed GitHub CLI and the system clock.
    pub fn production() -> Self {
        Self {
            endpoint: Endpoint::GitHub,
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(GitHubCli::installed()),
            transport: Arc::new(UreqTransport::default()),
        }
    }
}
