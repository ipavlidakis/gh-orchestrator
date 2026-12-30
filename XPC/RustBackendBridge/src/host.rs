//! Safe in-process entry for a Rust host. It is the C ABI without the pointers and holds no policy.

use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

static PLATFORM_CALLS: AtomicUsize = AtomicUsize::new(0);

const DATE: u32 = 1;
const URL: u32 = 2;
const REPOSITORY_ORDER: u32 = 3;
const DISPLAY_ORDER: u32 = 4;
const NAME_KEY: u32 = 5;
const JOB_EQUALITY: u32 = 6;
const URL_PARTS: u32 = 8;
const CANONICAL_NAME: u32 = 9;

/// The text conversions that the Swift host does with Foundation. `None` means the text is not
/// convertible. An implementation must not panic.
pub trait HostPlatform: Sync {
    /// Seconds from 1970 and nanoseconds.
    fn instant(&self, value: &str) -> Option<(i64, u32)>;
    fn url(&self, value: &str) -> Option<String>;
    /// The JSON object of `URLComponents` that the bridge reads: `scheme`, `host`, `port`,
    /// `hasUserInfo`, `path` and `encodedPath`.
    fn url_parts(&self, value: &str) -> Option<String>;
    fn repository_order(&self, left: &str, right: &str) -> std::cmp::Ordering;
    fn name_order(&self, left: &str, right: &str) -> std::cmp::Ordering;
    /// The key that makes two names the same name.
    fn name_key(&self, value: &str) -> String;
    fn same_job_name(&self, left: &str, right: &str) -> bool;
}

/// How many conversions the bridge asked for that no [`HostPlatform`] method covers. Each failed.
pub fn platform_calls() -> usize {
    PLATFORM_CALLS.load(Ordering::Relaxed)
}

/// ponytail: day starts have no conversion yet, and canonical names only for ASCII text, which is
/// already canonical (GitHub node IDs are ASCII). Status 2 fails the operation, so no date or name
/// is ever invented.
extern "C" fn convert(
    context: *mut c_void,
    _: u64,
    operation: u32,
    first: Bytes,
    second: Bytes,
    output: *mut u8,
    capacity: u32,
    result: *mut settings::PlatformResult,
) -> u32 {
    let supported = [
        DATE,
        URL,
        REPOSITORY_ORDER,
        DISPLAY_ORDER,
        NAME_KEY,
        JOB_EQUALITY,
        URL_PARTS,
        CANONICAL_NAME,
    ];
    if !supported.contains(&operation) {
        PLATFORM_CALLS.fetch_add(1, Ordering::Relaxed);
        return 2;
    }
    let (Some(text), Some(other)) = (utf8(&first), utf8(&second)) else {
        return 2;
    };
    // SAFETY: `apply` passes its platform, which outlives the call.
    let platform = unsafe { *context.cast::<&'static dyn HostPlatform>() };
    let mut reply = settings::PlatformResult::default();
    let converted = match operation {
        DATE => {
            let Some((seconds, nanos)) = platform.instant(text) else {
                return 1;
            };
            (reply.value, reply.nanos) = (seconds, nanos);
            None
        }
        URL => match platform.url(text) {
            Some(url) => Some(url),
            None => return 1,
        },
        URL_PARTS => match platform.url_parts(text) {
            Some(parts) => Some(parts),
            None => return 1,
        },
        NAME_KEY => Some(platform.name_key(text)),
        CANONICAL_NAME if text.is_ascii() => Some(text.to_owned()),
        CANONICAL_NAME => {
            PLATFORM_CALLS.fetch_add(1, Ordering::Relaxed);
            return 2;
        }
        order => {
            reply.value = match order {
                REPOSITORY_ORDER => platform.repository_order(text, other) as i64,
                DISPLAY_ORDER => platform.name_order(text, other) as i64,
                // Only equality matters here.
                _ => i64::from(!platform.same_job_name(text, other)),
            };
            None
        }
    };
    if let Some(converted) = converted {
        if converted.len() > capacity as usize {
            return 2;
        }
        // SAFETY: the bridge gives `capacity` writable bytes.
        unsafe { std::ptr::copy_nonoverlapping(converted.as_ptr(), output, converted.len()) };
        reply.count = converted.len() as u32;
    }
    // SAFETY: the bridge gives a writable result.
    unsafe { result.write(reply) };
    0
}

fn utf8(bytes: &Bytes) -> Option<&str> {
    if bytes.count == 0 {
        return Some("");
    }
    // SAFETY: the bridge keeps its bytes alive for this call.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(bytes.bytes, bytes.count as usize) })
        .ok()
}

/// The install scope. Each part must be non-zero.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HostScope {
    pub runtime: u128,
    pub account: u128,
    pub lease: u128,
}

fn id(value: u128) -> Id {
    Id {
        high: (value >> 64) as u64,
        low: value as u64,
    }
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

pub struct HostBridge {
    bridge: Bridge,
    platform: &'static dyn HostPlatform,
}

impl HostBridge {
    pub fn new(runtime: u128, platform: &'static dyn HostPlatform) -> Self {
        Self {
            bridge: Bridge::new(id(runtime)),
            platform,
        }
    }

    /// `gh_bridge_apply_with_settings`, with the same bounds and panic fence.
    pub fn apply(&mut self, command: HostCommand<'_>) -> u32 {
        let maximum_body = if command.tag == HTTP_COMPLETE {
            MAX_PATCH_BODY
        } else {
            MAX_BODY
        };
        if command.headers.len() > MAX_HEADERS || command.body.len() > maximum_body {
            return INVALID;
        }
        if self.bridge.poisoned {
            return FATAL;
        }
        let empty = || Bytes {
            bytes: std::ptr::null(),
            count: 0,
        };
        let header = Command {
            scope: Scope {
                runtime: id(command.scope.runtime),
                account: id(command.scope.account),
                lease: id(command.scope.lease),
            },
            token: command.token,
            instant_ms: command.instant_ms,
            unix_ms: command.unix_ms,
            tag: command.tag,
            code: command.code,
            headers: empty(),
            body: empty(),
        };
        let mut platform = self.platform;
        let callbacks = settings::Callbacks {
            convert,
            context: (&raw mut platform).cast(),
        };
        let bridge = &mut self.bridge;
        catch_unwind(AssertUnwindSafe(|| {
            bridge.apply(&header, command.headers, command.body, Some(callbacks))
        }))
        .unwrap_or_else(|_| {
            bridge.poisoned = true;
            FATAL
        })
    }

    /// `gh_bridge_next`. The payload is shared, so no buffer can be too small.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<HostEvent> {
        if self.bridge.poisoned {
            return None;
        }
        let Outgoing(event, bytes) = self.bridge.wire.borrow_mut().events.pop_front()?;
        if matches!(
            event.tag,
            1 | LARGE_START | PATCH_START | logs::START | actions_writes::START
        ) {
            self.bridge.state.attempts += 1;
        }
        Some(HostEvent {
            token: event.token,
            value: event.value,
            tag: event.tag,
            code: event.code,
            bytes,
        })
    }

    /// The `wake_ms` of `gh_bridge_state`: the next instant that needs a WAKE command, or zero.
    pub fn wake_ms(&self) -> u64 {
        let bridge = &self.bridge;
        let scheduler = bridge
            .scheduler
            .as_ref()
            .filter(|_| bridge.mode == Some(Mode::Integrated))
            .and_then(|runtime| runtime.driver.next_wake());
        bridge
            .coordinator
            .next_retry_at()
            .into_iter()
            .chain(scheduler)
            .min()
            .and_then(|time| u64::try_from(time.as_millis()).ok())
            .unwrap_or(0)
    }
}
