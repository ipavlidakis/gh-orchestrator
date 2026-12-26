#![cfg(target_os = "macos")]

use notifications_feature_core::Permission;
use raw_window_handle::HasWindowHandle;
use raw_window_handle::RawWindowHandle;
use std::ffi::{CStr, CString, c_char, c_void};
use std::{cell::RefCell, rc::Rc};

unsafe extern "C" {
    fn gh_macos_notifications_listen(callback: unsafe extern "C" fn(i32, *const c_char));
    fn gh_macos_notifications_scope(scope: *const c_char);
    fn gh_macos_notifications_permission(request: bool);
    fn gh_macos_notifications_system_settings();
    fn gh_macos_notifications_repository_menu(repository: *const c_char);
    fn gh_macos_notifications_focus_search(view: *mut c_void);
    fn gh_macos_notifications_toolbar(view: *mut c_void, query: *const c_char);
}

pub enum Event<'a> {
    Permission(Permission),
    Clicked(&'a str),
    Search(&'a str),
    Browse,
    Remove(&'a str),
    SelectSettingsPane(usize),
}

type Listener = dyn Fn(Event<'_>);

thread_local! {
    static EVENT: RefCell<Option<Rc<Listener>>> = const { RefCell::new(None) };
}

pub fn install(callback: impl Fn(Event<'_>) + 'static) {
    EVENT.with(|slot| slot.replace(Some(Rc::new(callback))));
    unsafe { gh_macos_notifications_listen(native_event) };
}

unsafe extern "C" fn native_event(event: i32, value: *const c_char) {
    if let Some(callback) = EVENT.with(|slot| slot.borrow().clone())
        && let Ok(value) = unsafe { CStr::from_ptr(value) }.to_str()
    {
        let event = match event {
            0 => Event::Permission(match value {
                "needed" => Permission::Needed,
                "denied" => Permission::Denied,
                "allowed" => Permission::Allowed,
                "quiet" => Permission::Quiet,
                "session" => Permission::Session,
                _ => Permission::Unknown,
            }),
            1 => Event::Clicked(value),
            2 => Event::Permission(Permission::Failed(value.to_owned())),
            3 => Event::Search(value),
            4 => Event::Browse,
            5 => Event::Remove(value),
            6 => match value.parse() {
                Ok(index) => Event::SelectSettingsPane(index),
                Err(_) => return,
            },
            _ => return,
        };
        callback(event);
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

pub fn focus_search(window: &impl HasWindowHandle) {
    unsafe { gh_macos_notifications_focus_search(view(window)) };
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

fn view(window: &impl HasWindowHandle) -> *mut c_void {
    let RawWindowHandle::AppKit(handle) = window.window_handle().expect("AppKit window").as_raw()
    else {
        unreachable!("macOS frontend requires AppKit");
    };
    handle.ns_view.as_ptr()
}
