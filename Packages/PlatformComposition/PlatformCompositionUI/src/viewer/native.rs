use super::{handle, open_browser, route, state::Resource, update};
use crate::{platform, sync_settings_visibility};
use gh_design_system::{TextFieldHandle, TextFieldModel};
use gpui::{App, Context, Window};
use pull_request_feature_ui::Viewer;
use serde_json::Value;

pub(super) use pull_request_feature_macos::{digest, focus_native, retire};
#[cfg(feature = "render-fixture")]
pub(super) use pull_request_feature_macos::{
    fixture_accessibility, fixture_arm_footer_menu, fixture_click, fixture_close, fixture_copy,
    fixture_drag, fixture_footer, fixture_press_link, fixture_report, fixture_review,
    fixture_space,
};

fn relative_time(seconds: f64) -> String {
    gh_platform_macos::viewer::relative_time(seconds)
}

pub(super) fn host() -> pull_request_feature_ui::host::NativeHost {
    pull_request_feature_ui::host::NativeHost {
        load_image: super::pictures::load_image,
        ..pull_request_feature_macos::host(relative_time)
    }
}

pub(super) fn mount_text_field(
    model: &TextFieldModel,
    edited: super::Edited,
    window: &mut Window,
    cx: &mut App,
) -> Option<Box<dyn TextFieldHandle>> {
    use gh_design_system::TextFieldPort;
    let edited = std::rc::Rc::new(edited);
    let edited = Box::new(move |value: String| {
        let edited = edited.clone();
        platform::update(move |cx| edited(value, cx));
    });
    gh_design_system_macos::NativeControls.mount_text_field(model, edited, window, cx)
}

pub(super) fn install(composition: &crate::Composition, window: &Window, id: u64) {
    let composition = std::rc::Rc::downgrade(composition);
    pull_request_feature_macos::install(window, id, move |id, section, generation, payload| {
        if let Some(composition) = composition.upgrade() {
            event(&composition, id, section, generation, payload);
        }
    });
}

/// AppKit lists windows by title. An observer also reaches a window that does not draw.
pub(super) fn keep_title(window: &mut Window, cx: &mut Context<Viewer>) {
    cx.observe_in(&cx.entity(), window, |viewer, _, window, _| {
        let title = viewer.state.listed_title();
        if window.window_title() != title {
            window.set_window_title(&title);
        }
    })
    .detach();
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
        if kind == "refresh" {
            update(id, cx, pull_request_feature_ui::Viewer::refresh);
            return;
        }
        if let Ok(Some(diff)) = window.update(cx, |viewer, _, _| viewer.native_diff.clone()) {
            match (kind, value["id"].as_str(), value["y"].as_f64()) {
                ("card-resized", Some(card), _) => {
                    diff.update(cx, |diff, cx| diff.card_resized(card, cx));
                    return;
                }
                ("card-scroll", Some(card), Some(y)) => {
                    let x = value["x"].as_f64().unwrap_or_default();
                    diff.update(cx, |diff, cx| diff.card_scroll(card, (x, y), cx));
                    return;
                }
                _ => {}
            }
        }
        if section == -3 {
            super::review_flow::sheet_action(composition, id, generation, &value, cx);
            return;
        }
        // The alert of a drawn page answers with no document.
        if section == -1 && kind == "delete-comment" {
            super::review_flow::document_action(composition, id, kind, &value, cx);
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
            "status-section" | "status-method" | "status-action" if section == 0 => {
                if let Some(choice) = value["value"].as_str() {
                    pull_request_feature_ui::status_card_event(id, kind, choice, cx);
                }
            }
            "remove-inline-annotation" if section == 1 => {
                super::review_flow::document_action(composition, id, kind, &value, cx);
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
                    .update(cx, |viewer, _, _| viewer.state.thread_url(thread, digest))
                    .ok()
                    .flatten();
                if let Some(url) = url {
                    route(composition, &url, cx);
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
                    Some("The document renderer stopped. Press Command-R to try again.".into());
            }),
            _ => {}
        }
    });
}
