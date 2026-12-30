//! Safe in-process entry for a Rust host. It is the C ABI without the pointers and holds no policy.

use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

static PLATFORM_CALLS: AtomicUsize = AtomicUsize::new(0);

/// How many platform conversions the bridge asked this entry for. Each one failed.
pub fn platform_calls() -> usize {
    PLATFORM_CALLS.load(Ordering::Relaxed)
}

/// ponytail: no conversions yet. Status 2 is the callback error that fails the operation, so no
/// date or order is ever invented. The dashboard and settings slice replaces this with a Rust
/// conversion trait.
extern "C" fn unsupported(
    _: *mut c_void, _: u64, _: u32, _: Bytes, _: Bytes, _: *mut u8, _: u32, _: *mut settings::PlatformResult,
) -> u32 {
    PLATFORM_CALLS.fetch_add(1, Ordering::Relaxed);
    2
}

/// The install scope. Each part must be non-zero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HostScope {
    pub runtime: u128,
    pub account: u128,
    pub lease: u128,
}

fn id(value: u128) -> Id {
    Id { high: (value >> 64) as u64, low: value as u64 }
}

/// One `GHBridgeCommand`.
pub struct HostCommand<'a> {
    pub scope: HostScope,
    pub tag: u32,
    pub code: u32,
    pub token: u64,
    pub instant_ms: u64,
    pub unix_ms: u64,
    pub headers: &'a [u8],
    pub body: &'a [u8],
}

/// One `GHBridgeEvent` with its payload.
pub struct HostEvent {
    pub token: u64,
    pub value: u64,
    pub tag: u32,
    pub code: u32,
    pub bytes: Arc<[u8]>,
}

pub struct HostBridge(Bridge);

impl HostBridge {
    pub fn new(runtime: u128) -> Self {
        Self(Bridge::new(id(runtime)))
    }

    /// `gh_bridge_apply_with_settings`, with the same bounds and panic fence.
    pub fn apply(&mut self, command: HostCommand<'_>) -> u32 {
        let maximum_body = if command.tag == HTTP_COMPLETE { MAX_PATCH_BODY } else { MAX_BODY };
        if command.headers.len() > MAX_HEADERS || command.body.len() > maximum_body {
            return INVALID;
        }
        if self.0.poisoned {
            return FATAL;
        }
        let empty = || Bytes { bytes: std::ptr::null(), count: 0 };
        let header = Command {
            scope: Scope {
                runtime: id(command.scope.runtime), account: id(command.scope.account), lease: id(command.scope.lease),
            },
            token: command.token,
            instant_ms: command.instant_ms,
            unix_ms: command.unix_ms,
            tag: command.tag,
            code: command.code,
            headers: empty(),
            body: empty(),
        };
        let callbacks = settings::Callbacks { convert: unsupported, context: std::ptr::null_mut() };
        let bridge = &mut self.0;
        catch_unwind(AssertUnwindSafe(|| bridge.apply(&header, command.headers, command.body, Some(callbacks))))
            .unwrap_or_else(|_| {
                bridge.poisoned = true;
                FATAL
            })
    }

    /// `gh_bridge_next`. The payload is shared, so no buffer can be too small.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<HostEvent> {
        if self.0.poisoned {
            return None;
        }
        let Outgoing(event, bytes) = self.0.wire.borrow_mut().events.pop_front()?;
        if matches!(event.tag, 1 | LARGE_START | PATCH_START | logs::START | actions_writes::START) {
            self.0.state.attempts += 1;
        }
        Some(HostEvent { token: event.token, value: event.value, tag: event.tag, code: event.code, bytes })
    }

    /// The `wake_ms` of `gh_bridge_state`: the next instant that needs a WAKE command, or zero.
    pub fn wake_ms(&self) -> u64 {
        let bridge = &self.0;
        let scheduler = bridge.scheduler.as_ref()
            .filter(|_| bridge.mode == Some(Mode::Integrated))
            .and_then(|runtime| runtime.driver.next_wake());
        bridge.coordinator.next_retry_at().into_iter().chain(scheduler).min()
            .and_then(|time| u64::try_from(time.as_millis()).ok()).unwrap_or(0)
    }
}
