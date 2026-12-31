use super::view;
use raw_window_handle::HasWindowHandle;
use std::ffi::{CString, c_char, c_void};

unsafe extern "C" {
    fn gh_macos_fixture_status();
    fn gh_macos_notifications_fixture_probe();
    fn gh_macos_notifications_fixture_permission(allowed: bool);
    fn gh_macos_fixture_key(key: u16, modifiers: u32);
    fn gh_macos_fixture_click(dashboard: bool, x: f64, y: f64);
    fn gh_macos_fixture_focus();
    fn gh_macos_fixture_order_out(view: *mut c_void);
    fn gh_macos_fixture_windows(choose: *const c_char);
    fn gh_macos_fixture_control(operation: i32);
    fn gh_macos_fixture_detach_tab(view: *mut c_void);
}

pub fn status() {
    unsafe { gh_macos_fixture_status() };
}

pub fn notification_probe() {
    unsafe { gh_macos_notifications_fixture_probe() };
}

pub fn notification_permission(allowed: bool) {
    unsafe { gh_macos_notifications_fixture_permission(allowed) };
}

pub fn key(key: u16, modifiers: u32) {
    unsafe { gh_macos_fixture_key(key, modifiers) };
}

pub fn click(dashboard: bool, x: f64, y: f64) {
    unsafe { gh_macos_fixture_click(dashboard, x, y) };
}

pub fn focus() {
    unsafe { gh_macos_fixture_focus() };
}

pub fn order_out(window: &impl HasWindowHandle) {
    unsafe { gh_macos_fixture_order_out(view(window)) };
}

/// As dragging the tab of the window out of its tab bar.
pub fn detach_tab(window: &impl HasWindowHandle) {
    unsafe { gh_macos_fixture_detach_tab(view(window)) };
}

pub fn control(operation: i32) {
    unsafe { gh_macos_fixture_control(operation) };
}

/// Reports the items of the windows menu. With text, it then chooses the items that
/// contain it.
pub fn windows_menu(choose: Option<&str>) {
    let choose = choose.and_then(|text| CString::new(text).ok());
    let text = choose
        .as_ref()
        .map_or(std::ptr::null(), |text| text.as_ptr());
    unsafe { gh_macos_fixture_windows(text) };
}
