use super::{handle, open_browser, route, state::Resource, update};
use crate::{platform, sync_settings_visibility};
use gpui::{Bounds, Pixels, Window};
use serde_json::Value;
use std::ffi::{CStr, CString, c_char, c_void};

unsafe extern "C" {
    fn gh_viewer_install(
        view: *mut c_void,
        id: u64,
        callback: unsafe extern "C" fn(u64, i32, u64, *const c_char),
    );
    fn gh_viewer_retire(view: *mut c_void, id: u64);
    fn gh_viewer_retire_file_document(id: u64, generation: u64);
    fn gh_viewer_layout(view: *mut c_void, id: u64, section: i32, x: f64, y: f64, w: f64, h: f64);
    fn gh_viewer_document(
        view: *mut c_void,
        id: u64,
        section: i32,
        generation: u64,
        json: *const c_char,
    );
    fn gh_viewer_focus(view: *mut c_void, id: u64, section: i32, backwards: bool) -> bool;
    fn gh_viewer_layout_footer(id: u64, x: f64, y: f64, w: f64, h: f64, json: *const c_char);
    fn gh_viewer_hide_footer(id: u64);
    fn gh_viewer_focus_footer(id: u64, backwards: bool);
    fn gh_viewer_focus_native(view: *mut c_void);
    fn gh_viewer_digest(text: *const c_char, out: *mut u8);
    fn gh_viewer_relative_time(seconds: f64, out: *mut u8, capacity: usize);
    fn gh_viewer_thread_title(text: *const c_char, out: *mut u8, capacity: usize);
}

pub(super) fn install(window: &Window, id: u64) {
    unsafe { gh_viewer_install(platform::view(window), id, event) };
}

pub(super) fn retire(window: &Window, id: u64) {
    unsafe { gh_viewer_retire(platform::view(window), id) };
}

pub(super) fn retire_file_document(id: u64, generation: u64) {
    unsafe { gh_viewer_retire_file_document(id, generation) };
}

pub(super) fn show(window: &Window) {
    platform::show_settings(window);
    platform::activate_settings(window);
}

pub(super) fn layout(window: &Window, id: u64, section: i32, bounds: Bounds<Pixels>) {
    unsafe {
        gh_viewer_layout(
            platform::view(window),
            id,
            section,
            bounds.origin.x.into(),
            bounds.origin.y.into(),
            bounds.size.width.into(),
            bounds.size.height.into(),
        );
    }
}

pub(super) fn document(window: &Window, id: u64, section: i32, generation: u64, value: &Value) {
    if let Ok(payload) = CString::new(value.to_string()) {
        unsafe {
            gh_viewer_document(
                platform::view(window),
                id,
                section,
                generation,
                payload.as_ptr(),
            )
        };
    }
}

pub(super) fn review_sheet(id: u64, payload: &Value) {
    unsafe extern "C" {
        fn gh_viewer_review_sheet(id: u64, payload: *const c_char);
    }
    if let Ok(payload) = CString::new(payload.to_string()) {
        unsafe { gh_viewer_review_sheet(id, payload.as_ptr()) };
    }
}

pub(super) fn focus(window: &Window, id: u64, section: i32, backwards: bool) -> bool {
    unsafe { gh_viewer_focus(platform::view(window), id, section, backwards) }
}

pub(super) fn focus_native(window: &Window) {
    unsafe { gh_viewer_focus_native(platform::view(window)) };
}

pub(super) fn layout_file_footer(id: u64, bounds: Bounds<Pixels>, value: &Value) {
    if let Ok(payload) = CString::new(value.to_string()) {
        unsafe {
            gh_viewer_layout_footer(
                id,
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
                payload.as_ptr(),
            )
        };
    }
}

pub(super) fn hide_file_footer(id: u64) {
    unsafe { gh_viewer_hide_footer(id) };
}

pub(super) fn focus_footer(id: u64, backwards: bool) {
    unsafe { gh_viewer_focus_footer(id, backwards) };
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
    CStr::from_bytes_until_nul(&out).map_or_else(
        |_| String::new(),
        |text| text.to_string_lossy().into_owned(),
    )
}

pub(super) fn thread_title(line: &str) -> String {
    let Ok(input) = CString::new(line) else {
        return line.to_owned();
    };
    let mut buffer = [0; 1024];
    unsafe { gh_viewer_thread_title(input.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
    CStr::from_bytes_until_nul(&buffer)
        .ok()
        .filter(|text| !text.is_empty())
        .map_or_else(
            || line.to_owned(),
            |text| text.to_string_lossy().into_owned(),
        )
}

unsafe extern "C" fn event(id: u64, section: i32, generation: u64, json: *const c_char) {
    let Ok(payload) = unsafe { CStr::from_ptr(json) }.to_str() else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return;
    };
    platform::update(|cx| {
        let Some(window) = handle(id, cx) else { return };
        let kind = value["kind"].as_str().unwrap_or("");
        if kind == "visibility" {
            sync_settings_visibility(cx);
            return;
        }
        if section == -3 {
            super::review_flow::sheet_action(id, generation, &value, cx);
            return;
        }
        let current = window
            .update(cx, |viewer, _, _| {
                if section == -2 {
                    viewer.shows_file_sidebar()
                } else {
                    viewer.accepts(section, generation)
                }
            })
            .unwrap_or(false);
        if !current {
            return;
        }
        match kind {
            "reply" | "resolve" if section == 0 || section == 1 => {
                super::review_flow::document_action(id, kind, &value, cx);
            }
            "line-comment" | "viewed-on-github" if section == 1 => {
                super::review_flow::document_action(id, kind, &value, cx);
            }
            "link" | "browser" => {
                if let Some(url) = value["url"].as_str() {
                    if kind == "browser" {
                        open_browser(url, cx);
                    } else {
                        route(url, cx);
                    }
                }
            }
            "replies" => {
                if let Some(thread) = value["id"].as_str() {
                    update(id, cx, |viewer| {
                        viewer.state.next(Resource::Replies(thread.to_owned()))
                    });
                }
            }
            "file-replies" => {
                if let Some(thread) = value["id"].as_str() {
                    update(id, cx, |viewer| {
                        viewer.state.next(Resource::FileReplies(thread.to_owned()));
                    });
                }
            }
            "diff-thread" => {
                let Some(thread) = value["id"].as_str() else {
                    return;
                };
                let url = window
                    .update(cx, |viewer, _, _| {
                        let thread = viewer
                            .state
                            .threads
                            .rows
                            .iter()
                            .find(|row| row.id == thread)?;
                        let digest = digest(&thread.path)?;
                        let line = thread
                            .line
                            .filter(|_| !thread.is_outdated)
                            .map(|line| {
                                format!(
                                    "{}{line}",
                                    if thread.diff_side.as_deref() == Some("LEFT") {
                                        "L"
                                    } else {
                                        "R"
                                    }
                                )
                            })
                            .unwrap_or_default();
                        let files = viewer
                            .state
                            .link
                            .canonical_url(gh_rust_frontend::viewer::Section::Files);
                        Some(format!("{files}#diff-{digest}{line}"))
                    })
                    .ok()
                    .flatten();
                if let Some(url) = url {
                    route(&url, cx);
                }
            }
            "toggle-file" => {
                if let Some(path) = value["path"].as_str() {
                    update(id, cx, |viewer| viewer.state.toggle_file(path));
                }
            }
            "visible-file" if section == 1 => {
                if let Some(path) = value["path"].as_str() {
                    window
                        .update(cx, |viewer, _, cx| {
                            if viewer.follow_visible_file(path) {
                                cx.notify();
                            }
                        })
                        .ok();
                }
            }
            "file-search" if section == -2 => {
                if let Some(query) = value["query"].as_str() {
                    window
                        .update(cx, |viewer, _, cx| {
                            viewer.sidebar.search(query.to_owned());
                            cx.notify();
                        })
                        .ok();
                }
            }
            "file-extension" if section == -2 => {
                window
                    .update(cx, |viewer, _, cx| {
                        viewer.sidebar.filter(value["extension"].as_str());
                        cx.notify();
                    })
                    .ok();
            }
            "focus-back" | "focus-forward" => {
                window
                    .update(cx, |viewer, window, cx| {
                        focus_native(window);
                        viewer.return_focus(kind == "focus-back", section == -2, window, cx);
                    })
                    .ok();
            }
            "renderer-error" => update(id, cx, |viewer| {
                viewer.state.renderer_error =
                    Some("The document renderer stopped. Use Refresh to try again.".into());
            }),
            _ => {}
        }
    });
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_click(window: &Window, x: f64, y: f64) {
    unsafe extern "C" {
        fn gh_viewer_fixture_click(view: *mut c_void, x: f64, y: f64);
    }
    unsafe { gh_viewer_fixture_click(platform::view(window), x, y) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_scroll_end(id: u64) {
    unsafe extern "C" {
        fn gh_viewer_fixture_scroll_end(id: u64);
    }
    unsafe { gh_viewer_fixture_scroll_end(id) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_arm_footer_menu(id: u64) {
    unsafe extern "C" {
        fn gh_viewer_fixture_arm_footer_menu(id: u64);
    }
    unsafe { gh_viewer_fixture_arm_footer_menu(id) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_footer(id: u64, query: bool, value: Option<&str>) {
    unsafe extern "C" {
        fn gh_viewer_fixture_footer(id: u64, query: bool, value: *const c_char);
    }
    let value = value.and_then(|value| CString::new(value).ok());
    unsafe {
        gh_viewer_fixture_footer(
            id,
            query,
            value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
        )
    };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_report(window: &Window) {
    unsafe extern "C" {
        fn gh_viewer_fixture_report(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_report(platform::view(window)) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_close(window: &Window) {
    unsafe extern "C" {
        fn gh_viewer_fixture_close(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_close(platform::view(window)) };
}

#[cfg(feature = "render-fixture")]
pub(super) fn fixture_space(window: &Window) {
    unsafe extern "C" {
        fn gh_viewer_fixture_space(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_space(platform::view(window)) };
}
