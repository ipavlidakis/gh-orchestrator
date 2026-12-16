use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rune::{NativeView, WindowHandle};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::NonNull;

pub const STATUS: i32 = 1;
pub const SETTINGS: i32 = 2;
pub const DISMISS: i32 = 3;
pub const APPEARANCE: i32 = 4;
pub const DRIVE_OPEN: i32 = 5;
pub const DRIVE_FILES: i32 = 6;
pub const DRIVE_CLOSE: i32 = 7;
pub const DRIVE_QUIT: i32 = 8;
pub const DRIVE_CAPTURE: i32 = 9;
pub const DRIVE_CONVERSATION: i32 = 17;
pub const DRIVE_REPLACE: i32 = 18;
pub const DRIVE_REVIEW: i32 = 19;
pub const REPLY: i32 = 10;
pub const SELECTION: i32 = 11;
pub const CLEAR_SELECTION: i32 = 12;
pub const TAB_EXIT: i32 = 13;
pub const USEFUL_DIFF: i32 = 14;
pub const DOCUMENT_ERROR: i32 = 15;
pub const DEFERRED: i32 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Surface {
    Conversation = 1,
    Files = 2,
}

#[derive(Clone, Copy)]
#[repr(i32)]
pub enum Window {
    Dashboard = 1,
    Settings = 2,
    Viewer = 3,
}

pub type Action = extern "C" fn(c_int, c_int, u64, c_int, c_int, c_int, c_int);

#[repr(C)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub valid: bool,
}

unsafe extern "C" {
    fn proof_install_status_item(action: Action);
    fn proof_remove_status_item();
    fn proof_enable_rune_document_tab_handoff();
    fn proof_dashboard_anchor(width: f64, height: f64) -> Anchor;
    fn proof_watch_window(view: *mut c_void, role: Window);
    fn proof_sync_dock(saved: bool);
    fn proof_log(event: *const c_char);
    fn proof_reduce_transparency() -> bool;
    fn proof_make_document(kind: Surface, revision: u64, action: Action) -> *mut c_void;
    fn proof_attach_document(document: *mut c_void, parent: *mut c_void);
    fn proof_hold_document_callback(document: *mut c_void);
    fn proof_release_document(document: *mut c_void);
    fn proof_capture_document(document: *mut c_void);
}

// Rune enters all these AppKit calls on its application thread. Raw views are
// borrowed for the synchronous call. The native document holder is ARC-owned.
pub fn install_status_item(action: Action) {
    unsafe {
        proof_enable_rune_document_tab_handoff();
        proof_install_status_item(action);
    }
}

pub fn remove_status_item() {
    unsafe { proof_remove_status_item() }
}

pub fn anchor(width: f64, height: f64) -> Anchor {
    unsafe { proof_dashboard_anchor(width, height) }
}

pub fn watch(window: &WindowHandle, role: Window) {
    if let Err(error) = window.with_raw_handle(|handle| {
        if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
            unsafe { proof_watch_window(handle.ns_view.as_ptr(), role) };
        }
    }) {
        eprintln!("Failed to observe fixture window: {error}");
    }
}

pub fn sync_dock(saved: bool) {
    unsafe { proof_sync_dock(saved) }
}

pub fn reduced_transparency() -> bool {
    unsafe { proof_reduce_transparency() }
}

pub fn log(event: &CStr) {
    unsafe { proof_log(event.as_ptr()) }
}

pub struct Document(NonNull<c_void>);

impl Document {
    pub fn mount(slot: &NativeView, kind: Surface, revision: u64, action: Action) -> Option<Self> {
        let RawWindowHandle::AppKit(parent) = slot.window_handle().ok()?.as_raw() else {
            return None;
        };
        let document = Self(NonNull::new(unsafe {
            proof_make_document(kind, revision, action)
        })?);
        unsafe { proof_attach_document(document.0.as_ptr(), parent.ns_view.as_ptr()) };
        slot.set_occupied(true);
        Some(document)
    }

    pub fn capture(&self) {
        unsafe { proof_capture_document(self.0.as_ptr()) }
    }

    pub fn hold_callback(&self) {
        unsafe { proof_hold_document_callback(self.0.as_ptr()) }
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        unsafe { proof_release_document(self.0.as_ptr()) }
    }
}
