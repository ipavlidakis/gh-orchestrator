use gh_design_system::{IconSource, Palette};
use gpui::{App, AsyncApp, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::{CString, c_char, c_void};

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

unsafe extern "C" {
    fn gh_macos_install(event: extern "C" fn(i32));
    fn gh_macos_watch(view: *mut c_void, dashboard: bool);
    fn gh_macos_dashboard(view: *mut c_void, show: bool, height: f64, restore_focus: bool) -> bool;
    fn gh_macos_resize_dashboard(view: *mut c_void, height: f64);
    fn gh_macos_visible(view: *mut c_void) -> bool;
    fn gh_macos_show_settings(view: *mut c_void);
    fn gh_macos_activate_settings(view: *mut c_void);
    fn gh_macos_set_dock(visible: bool);
    fn gh_macos_reduce_transparency() -> bool;
    fn gh_macos_open_url(url: *const c_char);
    fn gh_macos_copy(text: *const c_char);
    fn gh_macos_symbol(name: *const c_char, color: u32, pixels: *mut u8) -> bool;
    fn gh_macos_compare_names(left: *const c_char, right: *const c_char) -> i32;
    fn gh_macos_set_login(enabled: bool);
}

pub fn view(window: &Window) -> *mut c_void {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)
        .expect("AppKit window")
        .as_raw()
    else {
        unreachable!("macOS frontend requires AppKit");
    };
    handle.ns_view.as_ptr()
}

pub fn install(cx: &App) {
    APP.set(Some(cx.to_async()));
    unsafe { gh_macos_install(native_event) };
}

pub fn update(callback: impl FnOnce(&mut App)) {
    if let Some(app) = APP.with(|app| app.borrow().clone()) {
        app.update(callback);
    }
}

pub fn symbol(name: &str, color: u32) -> Option<gpui::RenderImage> {
    let name = CString::new(name).ok()?;
    let mut pixels = vec![0; 32 * 32 * 4];
    if !unsafe { gh_macos_symbol(name.as_ptr(), color, pixels.as_mut_ptr()) } {
        return None;
    }
    let buffer = image::RgbaImage::from_raw(32, 32, pixels)?;
    Some(gpui::RenderImage::new([image::Frame::new(buffer)]))
}

pub fn compare_names(left: &str, right: &str) -> Ordering {
    let (Ok(first), Ok(second)) = (CString::new(left), CString::new(right)) else {
        return left.cmp(right);
    };
    unsafe { gh_macos_compare_names(first.as_ptr(), second.as_ptr()) }.cmp(&0)
}

extern "C" fn native_event(event: i32) {
    update(|cx| match event {
        1 => crate::toggle_dashboard(cx),
        2 => crate::dispatch(gh_rust_frontend::frontend::Event::OpenSettings, cx),
        3 => crate::dismiss_dashboard(true, cx),
        4 => cx.refresh_windows(),
        5 => crate::sync_settings_visibility(cx),
        _ => {}
    });
}

pub fn watch(window: &Window, dashboard: bool) {
    unsafe { gh_macos_watch(view(window), dashboard) };
}

pub fn visible(window: &Window) -> bool {
    unsafe { gh_macos_visible(view(window)) }
}

pub fn dashboard(window: &Window, show: bool, height: f32, restore_focus: bool) -> bool {
    unsafe { gh_macos_dashboard(view(window), show, height.into(), restore_focus) }
}

pub fn resize_dashboard(window: &Window, height: f32) {
    unsafe { gh_macos_resize_dashboard(view(window), height.into()) };
}

pub fn show_settings(window: &Window) {
    unsafe { gh_macos_show_settings(view(window)) };
}

pub fn activate_settings(window: &Window) {
    unsafe { gh_macos_activate_settings(view(window)) };
}

pub fn set_dock(visible: bool) {
    unsafe { gh_macos_set_dock(visible) };
}

pub fn observe_appearance(window: &Window) {
    window
        .observe_window_appearance(|window, _| window.refresh())
        .detach();
}

pub fn open_url(url: &str) {
    if let Ok(url) = CString::new(url) {
        unsafe { gh_macos_open_url(url.as_ptr()) };
    }
}

pub fn copy(text: &str) {
    if let Ok(text) = CString::new(text) {
        unsafe { gh_macos_copy(text.as_ptr()) };
    }
}

pub fn set_login(enabled: bool) {
    unsafe { gh_macos_set_login(enabled) };
}

pub fn palette(window: &Window) -> Palette {
    let solid = unsafe { gh_macos_reduce_transparency() };
    Palette::for_window(window.appearance(), solid)
}

pub struct Symbols;

impl IconSource for Symbols {
    fn symbol(&self, name: &str, color: u32) -> Option<gpui::RenderImage> {
        symbol(name, color)
    }
}
