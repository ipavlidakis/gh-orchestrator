use super::view;
use raw_window_handle::HasWindowHandle;
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn gh_macos_notifications_listen(callback: unsafe extern "C" fn(i32, *const c_char));
    fn gh_macos_notifications_scope(scope: *const c_char);
    fn gh_macos_notifications_permission(request: bool);
    fn gh_macos_notifications_system_settings();
    fn gh_macos_notifications_repository_menu(repository: *const c_char);
    fn gh_macos_notifications_toolbar(view: *mut c_void, query: *const c_char);
}

type Event = fn(i32, &str);

thread_local! {
    static EVENT: Cell<Option<Event>> = const { Cell::new(None) };
}

pub fn install(callback: Event) {
    EVENT.set(Some(callback));
    unsafe { gh_macos_notifications_listen(native_event) };
}

unsafe extern "C" fn native_event(event: i32, value: *const c_char) {
    if let Some(callback) = EVENT.get()
        && let Ok(value) = unsafe { CStr::from_ptr(value) }.to_str()
    {
        callback(event, value);
    }
}

pub fn activate(scope: Option<&str>) {
    let scope = scope.and_then(|scope| CString::new(scope).ok());
    unsafe {
        gh_macos_notifications_scope(
            scope
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        )
    };
}

pub fn permission(request: bool) {
    unsafe { gh_macos_notifications_permission(request) };
}

pub fn system_settings() {
    unsafe { gh_macos_notifications_system_settings() };
}

pub fn repository_menu(repository: &str) {
    if let Ok(repository) = CString::new(repository) {
        unsafe { gh_macos_notifications_repository_menu(repository.as_ptr()) };
    }
}

pub fn toolbar(window: &impl HasWindowHandle, query: Option<&str>) {
    let query = query.and_then(|query| CString::new(query).ok());
    unsafe {
        gh_macos_notifications_toolbar(
            view(window),
            query
                .as_ref()
                .map_or(std::ptr::null(), |value| value.as_ptr()),
        )
    };
}
