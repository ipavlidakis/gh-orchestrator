use super::{handle, open_browser, route, state::Resource, update};
use crate::{platform, sync_settings_visibility};
use gh_platform_macos::viewer as native;
use gpui::{Bounds, Pixels, Window};
use serde_json::Value;

pub(super) use native::{
    digest, focus, focus_footer, focus_native, hide_file_footer, retire, retire_file_document,
    thread_title,
};
#[cfg(feature = "render-fixture")]
pub(super) use native::{
    fixture_arm_footer_menu, fixture_click, fixture_close, fixture_footer, fixture_report,
    fixture_scroll_end, fixture_space,
};

pub(super) fn relative_time(seconds: f64) -> String {
    if !seconds.is_finite() {
        return String::new();
    }
    const REFERENCE_DATE_UNIX_SECONDS: f64 = 978_307_200.;
    let updated = ((seconds + REFERENCE_DATE_UNIX_SECONDS) * 1_000.) as i64;
    gh_rust_frontend::time::relative_age(crate::clock::now_ms(), updated)
}

pub(super) fn install(window: &Window, id: u64) {
    native::install(window, id, event);
}

pub(super) fn show(window: &Window) {
    platform::show_settings(window);
    platform::activate_settings(window);
}

fn rectangle(bounds: Bounds<Pixels>) -> [f64; 4] {
    [
        bounds.origin.x.into(),
        bounds.origin.y.into(),
        bounds.size.width.into(),
        bounds.size.height.into(),
    ]
}

pub(super) fn layout(window: &Window, id: u64, section: i32, bounds: Bounds<Pixels>) {
    native::layout(window, id, section, rectangle(bounds));
}

pub(super) fn document(window: &Window, id: u64, section: i32, generation: u64, value: &Value) {
    native::document(window, id, section, generation, &value.to_string());
}

pub(super) fn review_sheet(id: u64, payload: &Value) {
    native::review_sheet(id, &payload.to_string());
}

pub(super) fn layout_file_footer(id: u64, bounds: Bounds<Pixels>, value: &Value) {
    native::layout_file_footer(id, rectangle(bounds), &value.to_string());
}

fn event(id: u64, section: i32, generation: u64, payload: &str) {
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
