//! Raw macOS host bindings for the signed v2 frontend adapter.
//! See FrontendBackend.h for buffer, callback and thread ownership.

use core::ffi::c_void;

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Host(pub u64);

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scope(pub u64);

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request(pub u64);

pub type Callback = unsafe extern "C" fn(*mut c_void, Request, u32, *const u8, usize);

pub const ROOT_SCOPE: Scope = Scope(0);
pub const ACCEPTED: i32 = 0;
pub const INVALID_ARGUMENT: i32 = 1;
pub const UNAVAILABLE: i32 = 2;
pub const WRONG_THREAD: i32 = 3;
pub const DEVICE_PROMPT: u32 = 1;
pub const SUCCESS: u32 = 2;
pub const FAILURE: u32 = 3;

unsafe extern "C" {
    pub fn gh_frontend_backend_v1_open(
        host: Host,
        bytes: *const u8,
        count: usize,
        scope: *mut Scope,
    ) -> i32;
    pub fn gh_frontend_backend_v1_submit(
        host: Host,
        scope: Scope,
        request: Request,
        bytes: *const u8,
        count: usize,
        context: *mut c_void,
        callback: Option<Callback>,
    ) -> i32;
    pub fn gh_frontend_backend_v1_cancel(host: Host, request: Request) -> i32;
    pub fn gh_frontend_backend_v1_close(host: Host, scope: Scope) -> i32;
    pub fn gh_frontend_backend_v1_shutdown(host: Host) -> i32;
}
