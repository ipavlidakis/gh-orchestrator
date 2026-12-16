use gpui::{App, AsyncApp, NativeView, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::ffi::{CStr, c_int, c_void};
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
pub const REPLY: i32 = 10;
pub const SELECTION: i32 = 11;
pub const CLEAR_SELECTION: i32 = 12;
pub const TAB_EXIT: i32 = 13;
pub const USEFUL_DIFF: i32 = 14;
pub const DOCUMENT_ERROR: i32 = 15;
pub const DEFERRED: i32 = 16;
pub const DRIVE_CONVERSATION: i32 = 17;
pub const DRIVE_REPLACE: i32 = 18;
pub const DRIVE_REVIEW: i32 = 19;

pub const DASHBOARD: i32 = 1;
pub const PREFERENCES: i32 = 2;
pub const VIEWER: i32 = 3;

pub const CONVERSATION: i32 = 1;
pub const FILES: i32 = 2;

#[derive(Clone, Copy)]
pub struct Event {
    pub action: i32,
    pub kind: i32,
    pub revision: u64,
    pub start: i32,
    pub end: i32,
    pub first_side: i32,
    pub last_side: i32,
}

type Action = extern "C" fn(c_int, c_int, u64, c_int, c_int, c_int, c_int);

unsafe extern "C" {
    fn proof_install_status_item(action: Action);
    fn proof_remove_status_item();
    fn proof_sync_dock(saved: bool);
    fn proof_dark() -> bool;
    fn proof_reduce_transparency() -> bool;
    fn proof_enable_rune_document_tab_handoff();
    fn proof_log(event: *const std::ffi::c_char);

    fn proof_make_document(kind: c_int, revision: u64, action: Action) -> *mut c_void;
    fn proof_document_view(document: *mut c_void) -> *mut c_void;
    fn proof_hold_document_callback(document: *mut c_void);
    fn proof_capture_document(document: *mut c_void);
    fn proof_release_document(document: *mut c_void);

    fn gpui_proof_defer(
        action: Action,
        event: c_int,
        kind: c_int,
        revision: u64,
        start: c_int,
        end: c_int,
        first: c_int,
        last: c_int,
    );
    fn gpui_proof_prepare();
    fn gpui_proof_watch(view: *mut c_void, role: c_int);
    fn gpui_proof_visible(view: *mut c_void) -> bool;
    fn gpui_proof_show_dashboard(view: *mut c_void) -> bool;
    fn gpui_proof_hide_dashboard(view: *mut c_void) -> bool;
    fn gpui_proof_show_window(view: *mut c_void);
    fn gpui_proof_report_metal(view: *mut c_void, role: c_int);
    fn gpui_proof_focus_document(view: *mut c_void);
}

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

fn view(window: &Window) -> *mut c_void {
    let handle = HasWindowHandle::window_handle(window).expect("macOS fixture window handle");
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        unreachable!("the fixture runs on AppKit");
    };
    handle.ns_view.as_ptr()
}

pub fn install(cx: &App) {
    APP.set(Some(cx.to_async()));
    // All platform functions and document callbacks run on GPUI's main thread.
    unsafe {
        gpui_proof_prepare();
        proof_install_status_item(enqueue);
        proof_enable_rune_document_tab_handoff();
    }
}

pub fn remove() {
    APP.set(None);
    unsafe { proof_remove_status_item() };
}

pub fn log(event: &CStr) {
    unsafe { proof_log(event.as_ptr()) };
}

pub fn appearance() -> (bool, bool) {
    unsafe { (proof_dark(), proof_reduce_transparency()) }
}

pub fn sync_dock(saved: bool) {
    unsafe { proof_sync_dock(saved) };
}

pub fn watch(window: &Window, role: i32) {
    unsafe { gpui_proof_watch(view(window), role) };
}

pub fn visible(window: &Window) -> bool {
    unsafe { gpui_proof_visible(view(window)) }
}

pub fn show_dashboard(window: &Window) -> bool {
    unsafe { gpui_proof_show_dashboard(view(window)) }
}

pub fn hide_dashboard(window: &Window) {
    if unsafe { gpui_proof_hide_dashboard(view(window)) } {
        log(c"dashboard-dismissed");
    }
}

pub fn show_window(window: &Window) {
    unsafe { gpui_proof_show_window(view(window)) };
}

pub fn report_metal(window: &Window, role: i32) {
    unsafe { gpui_proof_report_metal(view(window), role) };
}

extern "C" fn enqueue(
    action: i32,
    kind: i32,
    revision: u64,
    start: i32,
    end: i32,
    first: i32,
    last: i32,
) {
    // Defer to the next main-queue turn in case AppKit called us during a GPUI update.
    unsafe { gpui_proof_defer(dispatch, action, kind, revision, start, end, first, last) };
}

extern "C" fn dispatch(
    action: i32,
    kind: i32,
    revision: u64,
    start: i32,
    end: i32,
    first_side: i32,
    last_side: i32,
) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.update(|cx| {
            crate::handle(
                Event {
                    action,
                    kind,
                    revision,
                    start,
                    end,
                    first_side,
                    last_side,
                },
                cx,
            )
        });
    }
}

pub struct Document {
    // GPUI is detached before releasing the owning shared document and its delegate.
    native: Option<NativeView>,
    holder: NonNull<c_void>,
    view: NonNull<c_void>,
}

impl Document {
    pub fn new(kind: i32, revision: u64, window: &mut Window, cx: &mut App) -> Self {
        let holder = NonNull::new(unsafe { proof_make_document(kind, revision, enqueue) })
            .expect("shared fixture created a document");
        let view = NonNull::new(unsafe { proof_document_view(holder.as_ptr()) })
            .expect("shared fixture created a WKWebView");
        // The owned document retains the NSView. It has never been attached before this call.
        let native = unsafe { NativeView::new(view, window, cx) }
            .expect("a macOS GPUI window embeds NSView");
        Self {
            native: Some(native),
            holder,
            view,
        }
    }

    pub fn native(&self) -> NativeView {
        self.native.as_ref().expect("mounted document").clone()
    }

    pub fn focus(&self) {
        unsafe { gpui_proof_focus_document(self.view.as_ptr()) };
    }

    pub fn hold_callback(&self) {
        unsafe { proof_hold_document_callback(self.holder.as_ptr()) };
    }

    pub fn capture(&self) {
        unsafe { proof_capture_document(self.holder.as_ptr()) };
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        drop(self.native.take());
        unsafe { proof_release_document(self.holder.as_ptr()) };
    }
}

unsafe extern "C" {
    fn gpui_proof_make_editor(draft: *const std::ffi::c_char) -> *mut c_void;
    fn gpui_proof_read_editor(editor: *mut c_void, bytes: *mut u8, capacity: usize) -> usize;
    fn gpui_proof_focus_editor(editor: *mut c_void);
    fn gpui_proof_release_editor(editor: *mut c_void);
}

/// AppKit supplies only the multiline text-input primitive. The Rust viewer owns the draft.
pub struct Editor {
    native: Option<NativeView>,
    holder: NonNull<c_void>,
}

impl Editor {
    pub fn new(draft: &str, window: &mut Window, cx: &mut App) -> Self {
        let draft = std::ffi::CString::new(draft).unwrap_or_default();
        let holder = NonNull::new(unsafe { gpui_proof_make_editor(draft.as_ptr()) })
            .expect("AppKit created a text editor");
        // The scroll view is retained and has not been attached to any other hierarchy.
        let native = unsafe { NativeView::new(holder, window, cx) }
            .expect("a macOS GPUI window embeds NSView");
        Self {
            native: Some(native),
            holder,
        }
    }

    pub fn native(&self) -> NativeView {
        self.native.as_ref().expect("mounted editor").clone()
    }

    pub fn read(&self) -> Option<String> {
        // Both reads are synchronous on the main thread.
        let holder = self.holder.as_ptr();
        let length = unsafe { gpui_proof_read_editor(holder, std::ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        if unsafe { gpui_proof_read_editor(holder, bytes.as_mut_ptr(), length) } != length {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    pub fn focus(&self) {
        unsafe { gpui_proof_focus_editor(self.holder.as_ptr()) };
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        drop(self.native.take());
        unsafe { gpui_proof_release_editor(self.holder.as_ptr()) };
    }
}
