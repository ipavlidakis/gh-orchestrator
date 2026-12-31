#![cfg(target_os = "macos")]

#[cfg(feature = "fixture")]
pub mod fixture;
mod storage;
pub mod viewer;

pub use storage::FileStorage;

use gh_platform::{Appearance, Platform, WebUrl};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cmp::Ordering;
use std::ffi::{CString, c_char, c_void};
use std::{cell::RefCell, rc::Rc};

unsafe extern "C" {
    fn gh_macos_install(event: extern "C" fn(i32));
    fn gh_macos_copy_rich(pasteboard: *const c_char, text: *const c_char, html: *const c_char);
    fn gh_macos_dashboard_has_glass() -> bool;
    fn gh_macos_dashboard_glass(
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        filtered: bool,
        warning: bool,
    );
    fn gh_macos_dashboard_glass_outline(index: u8, rgba: u32);
    fn gh_macos_dashboard_category_glass(
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        selection: *const c_char,
    );
    fn gh_macos_dashboard_category_glass_outline(rgba: u32);
    fn gh_macos_watch(view: *mut c_void, dashboard: bool);
    fn gh_macos_tab_viewer(view: *mut c_void);
    fn gh_macos_tab_bar_height(view: *mut c_void) -> f64;
    fn gh_macos_dashboard(view: *mut c_void, show: bool, height: f64, restore_focus: bool) -> bool;
    fn gh_macos_resize_dashboard(view: *mut c_void, height: f64);
    fn gh_macos_visible(view: *mut c_void) -> bool;
    fn gh_macos_show_settings(view: *mut c_void);
    fn gh_macos_activate_settings(view: *mut c_void);
    fn gh_macos_set_dock(visible: bool);
    fn gh_macos_appearance() -> u32;
    fn gh_macos_open_url(url: *const c_char);
    fn gh_macos_compare_names(left: *const c_char, right: *const c_char) -> i32;
    fn gh_macos_set_login(enabled: bool);
}

#[derive(Clone, Copy)]
pub enum WindowEvent {
    ToggleDashboard,
    OpenSettings,
    DismissDashboard,
    AppearanceChanged,
    VisibilityChanged,
}

type WindowListener = dyn Fn(WindowEvent);

thread_local! {
    static WINDOW_EVENT: RefCell<Option<Rc<WindowListener>>> = const { RefCell::new(None) };
}

/// Exports the entry point expected by the Swift host. The Rust shell provides
/// a safe function receiving the copied settings path.
#[macro_export]
macro_rules! export_frontend_entry {
    ($run:path) => {
        /// # Safety
        /// The native caller must pass a valid NUL-terminated settings path and
        /// call this function on the macOS main thread.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn gh_macos_frontend_run(host: u64, path: *const ::std::ffi::c_char) {
            let path = unsafe { ::std::ffi::CStr::from_ptr(path) };
            $run(
                host,
                ::std::path::PathBuf::from(path.to_string_lossy().as_ref()),
            );
        }
    };
}

/// Puts a text and its HTML on the general pasteboard.
pub fn copy_rich(text: &str, html: &str) {
    // A zero byte ends a C string.
    let c = |value: &str| CString::new(value.replace('\0', "")).unwrap_or_default();
    let (text, html) = (c(text), c(html));
    unsafe { gh_macos_copy_rich(std::ptr::null(), text.as_ptr(), html.as_ptr()) };
}

pub fn install(event: impl Fn(WindowEvent) + 'static) {
    WINDOW_EVENT.with(|slot| slot.replace(Some(Rc::new(event))));
    unsafe { gh_macos_install(window_event) };
}

extern "C" fn window_event(event: i32) {
    let event = match event {
        1 => WindowEvent::ToggleDashboard,
        2 => WindowEvent::OpenSettings,
        3 => WindowEvent::DismissDashboard,
        4 => WindowEvent::AppearanceChanged,
        5 => WindowEvent::VisibilityChanged,
        _ => return,
    };
    if let Some(callback) = WINDOW_EVENT.with(|slot| slot.borrow().clone()) {
        callback(event);
    }
}

fn view(window: &impl HasWindowHandle) -> *mut c_void {
    let RawWindowHandle::AppKit(handle) = window.window_handle().expect("AppKit window").as_raw()
    else {
        unreachable!("macOS frontend requires AppKit");
    };
    handle.ns_view.as_ptr()
}

pub fn watch(window: &impl HasWindowHandle, dashboard: bool) {
    unsafe { gh_macos_watch(view(window), dashboard) };
}

/// Lets a pull request window share native tabs with the other ones. Call after `watch`.
pub fn tab_viewer(window: &impl HasWindowHandle) {
    unsafe { gh_macos_tab_viewer(view(window)) };
}

/// The height in points that the native tab bar takes from the content.
pub fn tab_bar_height(window: &impl HasWindowHandle) -> f64 {
    unsafe { gh_macos_tab_bar_height(view(window)) }
}

pub fn visible(window: &impl HasWindowHandle) -> bool {
    unsafe { gh_macos_visible(view(window)) }
}

pub fn dashboard(
    window: &impl HasWindowHandle,
    show: bool,
    height: f32,
    restore_focus: bool,
) -> bool {
    unsafe { gh_macos_dashboard(view(window), show, height.into(), restore_focus) }
}

pub fn resize_dashboard(window: &impl HasWindowHandle, height: f32) {
    unsafe { gh_macos_resize_dashboard(view(window), height.into()) };
}

pub fn show_settings(window: &impl HasWindowHandle) {
    unsafe { gh_macos_show_settings(view(window)) };
}

pub fn activate_settings(window: &impl HasWindowHandle) {
    unsafe { gh_macos_activate_settings(view(window)) };
}

pub struct MacPlatform;

impl Platform for MacPlatform {
    fn appearance(&self) -> Appearance {
        let flags = unsafe { gh_macos_appearance() };
        Appearance {
            dark: flags & 1 != 0,
            solid: flags & 2 != 0,
        }
    }

    fn set_dock_visible(&self, visible: bool) {
        unsafe { gh_macos_set_dock(visible) };
    }

    fn open_url(&self, url: &WebUrl) {
        if let Ok(url) = CString::new(url.argument()) {
            unsafe { gh_macos_open_url(url.as_ptr()) };
        }
    }

    fn set_login_enabled(&self, enabled: bool) {
        unsafe { gh_macos_set_login(enabled) };
    }

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        let (Ok(first), Ok(second)) = (CString::new(left), CString::new(right)) else {
            return left.cmp(right);
        };
        unsafe { gh_macos_compare_names(first.as_ptr(), second.as_ptr()) }.cmp(&0)
    }
}

pub fn dashboard_has_glass() -> bool {
    unsafe { gh_macos_dashboard_has_glass() }
}

pub fn dashboard_glass(frame: Option<[f64; 4]>, filtered: bool, warning: bool) {
    let [x, y, width, height] = frame.unwrap_or_default();
    unsafe { gh_macos_dashboard_glass(x, y, width, height, filtered, warning) }
}

pub fn dashboard_glass_outline(index: u8, rgba: u32) {
    unsafe { gh_macos_dashboard_glass_outline(index, rgba) }
}

pub fn dashboard_category_glass(frame: Option<[f64; 4]>, selection: &str) {
    let [x, y, width, height] = frame.unwrap_or_default();
    if let Ok(selection) = CString::new(selection) {
        unsafe { gh_macos_dashboard_category_glass(x, y, width, height, selection.as_ptr()) }
    }
}

pub fn dashboard_category_glass_outline(rgba: u32) {
    unsafe { gh_macos_dashboard_category_glass_outline(rgba) }
}
