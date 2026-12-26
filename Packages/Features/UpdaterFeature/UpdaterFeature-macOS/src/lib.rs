#![cfg(target_os = "macos")]

use gh_backend::public_releases::{self, METADATA_LIMIT};
use std::cell::Cell;
use updater_feature_core::{Effect, Response};

const RESPONSE_LIMIT: usize = METADATA_LIMIT + 32_768;

type Completion = extern "C" fn(u64, i32, *const u8, usize);
pub enum Reply {
    Checked(Box<Result<Response, String>>),
    Downloaded(Result<(), String>),
    InstallFailed(String),
}

type Version = fn(&str, &str);
type Completed = fn(u64, Reply);

unsafe extern "C" {
    fn gh_macos_updater_start(time_changed: extern "C" fn(bool));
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
    static TIME_CHANGED: Cell<Option<fn(bool)>> = const { Cell::new(None) };
    static VERSION: Cell<Option<Version>> = const { Cell::new(None) };
    static REPLY: Cell<Option<Completed>> = const { Cell::new(None) };
}

pub fn start(time_changed: fn(bool), reply: Completed) {
    TIME_CHANGED.set(Some(time_changed));
    REPLY.set(Some(reply));
    unsafe { gh_macos_updater_start(time_changed_received) };
}

pub fn stop() {
    unsafe { gh_macos_updater_stop() };
}

pub fn version(reply: Version) {
    VERSION.set(Some(reply));
    unsafe { gh_macos_updater_version(version_received) };
    VERSION.set(None);
}

pub fn request(effect: Effect) {
    let (kind, id, bytes) = match effect {
        Effect::Check { id, validator } => (1, id, public_releases::check_payload(validator)),
        Effect::Download { id, offer } => (
            2,
            id,
            public_releases::download_payload(&offer.version, &offer.dmg, &offer.checksum),
        ),
        Effect::Install { id } => (3, id, Vec::new()),
        Effect::Discard { id } => (4, id, Vec::new()),
    };
    unsafe { gh_macos_updater_request(kind, id, bytes.as_ptr(), bytes.len(), completed) };
}

extern "C" fn time_changed_received(woke: bool) {
    if let Some(time_changed) = TIME_CHANGED.get() {
        time_changed(woke);
    }
}

extern "C" fn version_received(_: u64, _: i32, bytes: *const u8, count: usize) {
    if let Some(reply) = VERSION.get()
        && let Ok(text) = std::str::from_utf8(unsafe { input(bytes, count, RESPONSE_LIMIT) })
        && let Some((version, build)) = text.split_once('\n')
    {
        reply(version, build);
    }
}

extern "C" fn completed(id: u64, code: i32, bytes: *const u8, count: usize) {
    if let Some(reply) = REPLY.get() {
        let bytes = unsafe { input(bytes, count, RESPONSE_LIMIT) };
        let error = || String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
        let result = match code {
            1 => Reply::Checked(Box::new(public_releases::response(bytes))),
            -1 => Reply::Checked(Box::new(Err(error()))),
            2 => Reply::Downloaded(Ok(())),
            -2 => Reply::Downloaded(Err(error())),
            -3 => Reply::InstallFailed(error()),
            _ => return,
        };
        reply(id, result);
    }
}

unsafe fn input<'a>(bytes: *const u8, count: usize, limit: usize) -> &'a [u8] {
    if bytes.is_null() || count == 0 || count > limit {
        return &[];
    }
    // Swift keeps the owned buffer alive through the callback.
    unsafe { std::slice::from_raw_parts(bytes, count) }
}
