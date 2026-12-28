use super::{handle, open_browser, route, state::Resource, update};
use crate::{platform, sync_settings_visibility};
use gpui::Window;
use serde_json::Value;

pub(super) use pull_request_feature_macos::{digest, focus_native, retire};
#[cfg(feature = "render-fixture")]
pub(super) use pull_request_feature_macos::{
    fixture_arm_footer_menu, fixture_click, fixture_close, fixture_footer, fixture_report,
    fixture_review, fixture_scroll_end, fixture_space,
};

pub(super) fn relative_time(seconds: f64) -> String {
    gh_platform_macos::viewer::relative_time(seconds)
}

pub(super) fn install(composition: &crate::Composition, window: &Window, id: u64) {
    let composition = std::rc::Rc::downgrade(composition);
    pull_request_feature_macos::install(window, id, move |id, section, generation, payload| {
        if let Some(composition) = composition.upgrade() {
            event(&composition, id, section, generation, payload);
        }
    });
}

pub(super) fn show(window: &Window) {
    platform::show_settings(window);
    platform::activate_settings(window);
}

fn event(composition: &crate::Composition, id: u64, section: i32, generation: u64, payload: &str) {
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return;
    };
    platform::update(|cx| {
        let Some(window) = handle(id, cx) else { return };
        let kind = value["kind"].as_str().unwrap_or("");
        if kind == "visibility" {
            sync_settings_visibility(composition, cx);
            return;
        }
        if section == -3 {
            super::review_flow::sheet_action(composition, id, generation, &value, cx);
            return;
        }
        if kind == "avatar" {
            if let (Some(address), Some(png)) = (
                value["url"].as_str(),
                value["data"]
                    .as_str()
                    .and_then(gh_backend::viewer::patch_bytes),
            ) {
                update(id, cx, |viewer| viewer.set_avatar(address.to_owned(), png));
            }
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
            "reply" | "resolve" | "delete-comment" if section == 0 || section == 1 => {
                super::review_flow::document_action(composition, id, kind, &value, cx);
            }
            "task" | "title" if section == 0 => {
                super::review_flow::document_action(composition, id, kind, &value, cx);
            }
            "line-comment" | "remove-inline-annotation" if section == 1 => {
                super::review_flow::document_action(composition, id, kind, &value, cx);
            }
            "set-viewed" if section == 1 => {
                if let Some(path) = value["path"].as_str() {
                    super::viewed::toggle(composition, id, path, cx);
                }
            }
            "link" | "browser" => {
                if let Some(url) = value["url"].as_str() {
                    if kind == "browser" {
                        open_browser(composition, url, cx);
                    } else {
                        route(composition, url, cx);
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
                            .canonical_url(platform_composition_core::viewer::Section::Files);
                        Some(format!("{files}#diff-{digest}{line}"))
                    })
                    .ok()
                    .flatten();
                if let Some(url) = url {
                    route(composition, &url, cx);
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
