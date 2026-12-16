use super::{handle, open_browser, route, state::Resource, update};
use crate::{platform, sync_settings_visibility};
use gpui::{Bounds, Pixels, Window};
use serde_json::Value;
use std::ffi::{c_void, CStr, CString, c_char};

unsafe extern "C" {
    fn gh_viewer_install(view: *mut c_void, id: u64, callback: unsafe extern "C" fn(u64, i32, u64, *const c_char));
    fn gh_viewer_retire(view: *mut c_void, id: u64);
    fn gh_viewer_show(view: *mut c_void);
    fn gh_viewer_layout(view: *mut c_void, id: u64, section: i32, x: f64, y: f64, w: f64, h: f64);
    fn gh_viewer_document(view: *mut c_void, id: u64, section: i32, generation: u64, json: *const c_char);
    fn gh_viewer_focus(view: *mut c_void, id: u64, section: i32, backwards: bool) -> bool;
    fn gh_viewer_focus_native(view: *mut c_void);
    fn gh_viewer_digest(text: *const c_char, out: *mut u8);
    fn gh_viewer_relative_time(seconds: f64, out: *mut u8, capacity: usize);
}

pub(super) fn install(window: &Window, id: u64) {
    unsafe { gh_viewer_install(platform::view(window), id, event) };
}

pub(super) fn retire(window: &Window, id: u64) {
    unsafe { gh_viewer_retire(platform::view(window), id) };
}

pub(super) fn show(window: &Window) {
    unsafe { gh_viewer_show(platform::view(window)) };
}

pub(super) fn layout(window: &Window, id: u64, section: i32, bounds: Bounds<Pixels>) {
    unsafe {
        gh_viewer_layout(platform::view(window), id, section, bounds.origin.x.into(),
            bounds.origin.y.into(), bounds.size.width.into(), bounds.size.height.into());
    }
}

pub(super) fn document(window: &Window, id: u64, section: i32, generation: u64, value: &Value) {
    if let Ok(payload) = CString::new(value.to_string()) {
        unsafe { gh_viewer_document(platform::view(window), id, section, generation, payload.as_ptr()) };
    }
}

pub(super) fn focus(window: &Window, id: u64, section: i32, backwards: bool) -> bool {
    unsafe { gh_viewer_focus(platform::view(window), id, section, backwards) }
}

pub(super) fn digest(path: &str) -> Option<String> {
    let path = CString::new(path).ok()?;
    let mut out = [0; 32];
    unsafe { gh_viewer_digest(path.as_ptr(), out.as_mut_ptr()) };
    Some(out.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn relative_time(seconds: f64) -> String {
    let mut out = [0; 128];
    unsafe { gh_viewer_relative_time(seconds, out.as_mut_ptr(), out.len()) };
    CStr::from_bytes_until_nul(&out).map_or_else(|_| String::new(), |text| text.to_string_lossy().into_owned())
}

unsafe extern "C" fn event(id: u64, section: i32, generation: u64, json: *const c_char) {
    let Ok(payload) = unsafe { CStr::from_ptr(json) }.to_str() else { return };
    let Ok(value) = serde_json::from_str::<Value>(payload) else { return };
    platform::update(|cx| {
        let Some(window) = handle(id, cx) else { return };
        let kind = value["kind"].as_str().unwrap_or("");
        if kind == "visibility" {
            sync_settings_visibility(cx);
            return;
        }
        let current = window.update(cx, |viewer, _, _| viewer.accepts(section, generation)).unwrap_or(false);
        if !current { return; }
        match kind {
            "link" | "browser" => {
                if let Some(url) = value["url"].as_str() {
                    if kind == "browser" { open_browser(url, cx); } else { route(url, cx); }
                }
            }
            "replies" => {
                if let Some(thread) = value["id"].as_str() {
                    update(id, cx, |viewer| viewer.state.next(Resource::Replies(thread.to_owned())));
                }
            }
            "diff-thread" => {
                if let Some(thread) = value["id"].as_str() {
                    update(id, cx, |viewer| {
                        if let Some(path) = viewer.state.threads.rows.iter().find(|row| row.id == thread).map(|row| row.path.clone()) {
                            viewer.state.select_section(gh_rust_frontend::viewer::Section::Files);
                            viewer.thread_file = Some(path);
                        }
                    });
                }
            }
            "toggle-file" => {
                if let Some(path) = value["path"].as_str() {
                    update(id, cx, |viewer| viewer.state.toggle_file(path));
                }
            }
            "focus-back" | "focus-forward" => {
                window.update(cx, |viewer, window, cx| {
                    unsafe { gh_viewer_focus_native(platform::view(window)) };
                    viewer.return_focus(kind == "focus-back", window, cx);
                }).ok();
            }
            "renderer-error" => update(id, cx, |viewer| {
                viewer.state.renderer_error = Some("The document renderer stopped. Use Refresh to try again.".into());
            }),
            _ => {}
        }
    });
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_report(window: &Window) {
    unsafe extern "C" { fn gh_viewer_fixture_report(view: *mut c_void); }
    unsafe { gh_viewer_fixture_report(platform::view(window)) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_close(window: &Window) {
    unsafe extern "C" { fn gh_viewer_fixture_close(view: *mut c_void); }
    unsafe { gh_viewer_fixture_close(platform::view(window)) };
}
