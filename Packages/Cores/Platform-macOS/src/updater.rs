use std::cell::Cell;

type Completion = extern "C" fn(u64, i32, *const u8, usize);
type Reply = fn(u64, i32, &[u8]);

unsafe extern "C" {
    fn gh_macos_updater_start(wake: extern "C" fn());
    fn gh_macos_updater_stop();
    fn gh_macos_updater_version(complete: Completion);
    fn gh_macos_updater_request(
        kind: i32,
        id: u64,
        bytes: *const u8,
        count: usize,
        complete: Completion,
    );
}

thread_local! {
    static WAKE: Cell<Option<fn()>> = const { Cell::new(None) };
    static VERSION: Cell<Option<Reply>> = const { Cell::new(None) };
    static REPLY: Cell<Option<Reply>> = const { Cell::new(None) };
    static RESPONSE_LIMIT: Cell<usize> = const { Cell::new(0) };
}

pub fn start(wake: fn(), reply: Reply) {
    WAKE.set(Some(wake));
    REPLY.set(Some(reply));
    unsafe { gh_macos_updater_start(woke) };
}

pub fn stop() {
    unsafe { gh_macos_updater_stop() };
}

pub fn version(reply: Reply, response_limit: usize) {
    RESPONSE_LIMIT.set(response_limit);
    VERSION.set(Some(reply));
    unsafe { gh_macos_updater_version(version_received) };
    VERSION.set(None);
}

pub fn request(kind: i32, id: u64, bytes: &[u8]) {
    unsafe { gh_macos_updater_request(kind, id, bytes.as_ptr(), bytes.len(), completed) };
}

extern "C" fn woke() {
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

extern "C" fn version_received(id: u64, code: i32, bytes: *const u8, count: usize) {
    if let Some(reply) = VERSION.get() {
        reply(id, code, unsafe {
            input(bytes, count, RESPONSE_LIMIT.get())
        });
    }
}

extern "C" fn completed(id: u64, code: i32, bytes: *const u8, count: usize) {
    if let Some(reply) = REPLY.get() {
        reply(id, code, unsafe {
            input(bytes, count, RESPONSE_LIMIT.get())
        });
    }
}

unsafe fn input<'a>(bytes: *const u8, count: usize, limit: usize) -> &'a [u8] {
    if bytes.is_null() || count == 0 || count > limit {
        return &[];
    }
    // Swift keeps the owned buffer alive through the callback.
    unsafe { std::slice::from_raw_parts(bytes, count) }
}
