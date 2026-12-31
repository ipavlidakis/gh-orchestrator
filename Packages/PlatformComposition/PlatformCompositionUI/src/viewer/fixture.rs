use super::BackendFailure;
use super::{
    Windows, complete, handle, native, route,
    state::{Read, Resource},
    update,
};
use gh_design_system::menu::{Menu, MenuEntry};
use gpui::{App, Bounds, FocusHandle, Pixels, Window};
use platform_composition_core::viewer::Section;
use serde_json::json;
use std::time::Duration;

#[path = "conversation_fixture.rs"]
mod conversation_fixture;

type MenuCompletion = Box<dyn FnOnce(Option<String>, &mut App)>;

thread_local! {
    static MENU: std::cell::RefCell<Option<(Option<FocusHandle>, MenuCompletion)>> =
        const { std::cell::RefCell::new(None) };
    static FAIL_CHECKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static ALL_VIEWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static NO_PATCHES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SLOW_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REVISED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(in crate::viewer) fn record(kind: &str, value: &str) {
    eprintln!("viewer {kind} {value}");
}

pub(super) fn show_menu(
    model: &Menu,
    anchor: Bounds<Pixels>,
    window: &Window,
    completion: MenuCompletion,
    cx: &App,
) {
    let focused = window.focused(cx);
    let entries: Vec<_> = model
        .entries
        .iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item(item) => Some((item.id.as_str(), item.checked)),
            _ => None,
        })
        .collect();
    eprintln!(
        "viewer diff menu opened anchor={anchor:?} focused={} entries={entries:?}",
        focused.is_some()
    );
    MENU.replace(Some((focused, completion)));
}

pub(crate) fn command(composition: &crate::Composition, line: &str, cx: &mut App) -> bool {
    if conversation_fixture::command(composition, line, cx)
        || super::review_fixture::command(composition, line, cx)
        || super::merge_fixture::command(line, cx)
    {
        return true;
    }
    if line == "viewer-preference-in-app" {
        crate::dispatch(
            composition,
            platform_composition_core::frontend::Event::ChangeSettings(
                platform_composition_core::settings::SettingsChange::OpenDestination(
                    platform_composition_core::settings::OpenDestination::InApp,
                ),
            ),
            cx,
        );
        return true;
    }
    if let Some(url) = line.strip_prefix("viewer-open ") {
        route(composition, url, cx);
        return true;
    }
    let ids: Vec<_> = cx
        .global::<Windows>()
        .entries
        .values()
        .map(|entry| entry.id)
        .collect();
    if let Some(id) = ids.iter().max()
        && super::diff_fixture::command(*id, line, cx)
    {
        return true;
    }
    if let Some(choice) = line.strip_prefix("viewer-diff-menu-result ") {
        if let Some((focused, completion)) = MENU.take() {
            with_last(&ids, cx, |id, cx| {
                let Some(handle) = handle(id, cx) else { return };
                let before = handle
                    .update(cx, |viewer, _, _| viewer.state.files_version)
                    .ok();
                completion((choice != "cancel").then(|| choice.into()), cx);
                let _ = handle.update(cx, |viewer, window, cx| {
                    let retained = focused.is_some() && window.focused(cx) == focused;
                    let after = viewer.state.files_version;
                    eprintln!("viewer diff menu result={choice} focus_retained={retained} version_before={before:?} version_after={after}");
                });
            });
        }
        return true;
    }
    if let Some(action) = line.strip_prefix("viewer-native ") {
        with_last(&ids, cx, |id, _| native::fixture_review(id, action));
        return true;
    }
    if let Some(query) = line.strip_prefix("viewer-search ") {
        with_last(&ids, cx, |id, _| {
            native::fixture_footer(id, true, Some(query))
        });
        return true;
    }
    if let Some(extension) = line.strip_prefix("viewer-extension ") {
        with_last(&ids, cx, |id, _| {
            native::fixture_footer(id, false, Some(extension))
        });
        return true;
    }
    if let Some((x, y)) = line
        .strip_prefix("viewer-click ")
        .and_then(|point| point.split_once(' '))
        && let (Ok(x), Ok(y)) = (x.parse::<f64>(), y.parse::<f64>())
    {
        with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                window
                    .update(cx, |_, window, _| native::fixture_click(window, x, y))
                    .ok();
            }
        });
        return true;
    }
    if let Some((x, y)) = line
        .strip_prefix("viewer-gpui-click ")
        .and_then(|point| point.split_once(' '))
        && let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>())
    {
        with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let position = gpui::point(gpui::px(x), gpui::px(y));
                    window.dispatch_event(
                        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                            position,
                            click_count: 1,
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            }
        });
        return true;
    }
    // Turns the wheel over the sidebar. A negative distance shows the lower sections.
    if let Some(distance) = line
        .strip_prefix("viewer-sidebar-scroll ")
        .and_then(|distance| distance.parse::<f32>().ok())
    {
        with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let size = window.viewport_size();
                    window.dispatch_event(
                        gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                            position: gpui::point(size.width - gpui::px(100.), size.height / 2.),
                            delta: gpui::ScrollDelta::Pixels(gpui::point(
                                gpui::px(0.),
                                gpui::px(distance),
                            )),
                            ..Default::default()
                        }),
                        cx,
                    );
                });
            }
        });
        return true;
    }
    let key = match line {
        "viewer-key tab" => Some("tab"),
        "viewer-key space" => Some("space"),
        "viewer-key left" => Some("left"),
        "viewer-key right" => Some("right"),
        "viewer-key up" => Some("up"),
        "viewer-key down" => Some("down"),
        "viewer-key enter" => Some("enter"),
        "viewer-key escape" => Some("escape"),
        "viewer-key apply" => Some("cmd-enter"),
        "viewer-key copy" => Some("cmd-c"),
        "viewer-key select-all" => Some("cmd-a"),
        _ => None,
    };
    if let Some(key) = key
        && let Ok(key) = gpui::Keystroke::parse(key)
    {
        with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let handled = window.dispatch_keystroke(key, cx);
                    record("key-handled", &handled.to_string());
                });
            }
        });
        return true;
    }
    match line {
        "viewer-minimum-size" => with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                let _ = window.update(cx, |_, window, _| {
                    window.resize(gpui::size(gpui::px(860.), gpui::px(600.)));
                });
            }
        }),
        // Shows the whole inspector in one capture.
        "viewer-tall" => with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                let _ = window.update(cx, |_, window, _| {
                    window.resize(gpui::size(gpui::px(1180.), gpui::px(1080.)));
                });
            }
        }),
        "viewer-arm-footer-menu" => {
            with_last(&ids, cx, |id, _| native::fixture_arm_footer_menu(id))
        }
        "viewer-clear-search" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, true, None))
        }
        "viewer-all-extensions" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, false, None))
        }
        // Every file starts viewed, so the diff page shows only collapsed headers.
        "viewer-all-viewed" => ALL_VIEWED.set(!ALL_VIEWED.get()),
        "viewer-no-patches" => NO_PATCHES.set(!NO_PATCHES.get()),
        // Keeps later reads in flight long enough to capture their progress.
        "viewer-slow-reads" => SLOW_READS.set(!SLOW_READS.get()),
        "viewer-fail-checks-refresh" => with_last(&ids, cx, |id, cx| {
            FAIL_CHECKS.set(true);
            update(id, cx, super::Viewer::refresh);
        }),
        "viewer-mismatch-checks-head" => with_last(&ids, cx, |id, cx| {
            REVISED.set(true);
            update(id, cx, |view| view.state.refresh_checks());
        }),
        "viewer-rotate-head" => with_last(&ids, cx, |id, cx| {
            REVISED.set(true);
            record("fixture", "head changed");
            update(id, cx, |view| view.state.refresh());
        }),
        "viewer-space" => with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                window
                    .update(cx, |_, window, _| native::fixture_space(window))
                    .ok();
            }
        }),
        "viewer-long-title" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| {
                if let Some(summary) = view.state.summary.as_mut() {
                    summary.title = "Keep cached branch metadata available during repeated reconnects while preserving review drafts and pending comments across every changed file".into();
                }
            });
        }),
        "viewer-report" => {
            record("window-count", &ids.len().to_string());
            record("visible-count", &super::window_count(cx).to_string());
            for id in ids {
                if let Some(handle) = handle(id, cx) {
                    handle.update(cx, |viewer, window, _| {
                        eprintln!("viewer state id={id} section={:?} file={:?} comment={:?} rev={} activity={} checks={} files={} errors={:?} renderer={:?}",
                            viewer.state.section, viewer.state.selected.as_ref().map(|selection| &selection.path),
                            viewer.state.comment_focus, viewer.state.file_document,
                            viewer.state.activity.rows.len(), viewer.state.checks.rows.rows.len(), viewer.state.files.rows.len(),
                            viewer.state.errors, viewer.state.renderer_error);
                        if viewer.state.section == Section::Files {
                            eprintln!("viewer sidebar visible={:?} matched={} viewed={}",
                                viewer.sidebar.visible_file, viewer.sidebar.paths.len(), viewer.sidebar.viewed);
                        }
                        native::fixture_report(window);
                    }).ok();
                }
            }
        }
        "viewer-refresh" => with_last(&ids, cx, |id, cx| update(id, cx, super::Viewer::refresh)),
        "viewer-conversation" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| {
                view.state.select_section(Section::Conversation)
            })
        }),
        "viewer-failed-job" => with_last(&ids, cx, super::actions::open_fixture_job),
        "viewer-capture" => with_last(&ids, cx, |id, cx| {
            let Some(directory) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY") else {
                return;
            };
            let Some(view) = handle(id, cx) else { return };
            let path = std::path::PathBuf::from(directory).join("viewer-checks.png");
            let _ = gpui::AnyWindowHandle::from(view).update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                crate::fixture::capture_window(window, path)
            });
        }),
        "viewer-checks" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Checks))
        }),
        "viewer-files" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Files))
        }),
        "viewer-detach-tab" => with_last(&ids, cx, |id, cx| {
            if let Some(handle) = handle(id, cx) {
                handle
                    .update(cx, |_, window, _| {
                        gh_platform_macos::fixture::detach_tab(window)
                    })
                    .ok();
            }
        }),
        "viewer-close" => with_last(&ids, cx, |id, cx| {
            if let Some(handle) = handle(id, cx) {
                handle
                    .update(cx, |_, window, _| native::fixture_close(window))
                    .ok();
            }
        }),
        _ => return false,
    }
    true
}

fn with_last(ids: &[u64], cx: &mut App, use_id: impl FnOnce(u64, &mut App)) {
    if let Some(id) = ids.iter().max() {
        use_id(*id, cx);
    }
}

pub(super) fn submit(id: u64, read: Read, cx: &mut App) {
    eprintln!(
        "viewer read id={id} resource={:?} after={:?} offset={}",
        read.resource, read.after, read.offset
    );
    let mut response = response(&read);
    conversation_fixture::same_bodies(&read, &mut response);
    super::review_data::apply(&read, &mut response);
    let refused = super::metadata_fixture::apply(&read, &mut response).err();
    super::merge_fixture::apply(&read, &mut response);
    if let Some(response) = super::diff_fixture::response(&read, &response) {
        cx.defer(move |cx| complete(id, read, Ok(response), cx));
        return;
    }
    let slow = SLOW_READS.get();
    let fail = read.resource == Resource::Checks && FAIL_CHECKS.replace(false);
    if read.resource == Resource::Checks && read.after.is_none() {
        match std::env::var("GHO_FRONTEND_VIEWER_CHECKS_FIXTURE").as_deref() {
            Ok("empty") => {
                response["checks"] = page(Vec::new(), None);
                response["rollupState"] = serde_json::Value::Null;
                response["actionsReference"] = serde_json::Value::Null;
                record("fixture", "empty checks page");
            }
            Ok("skipped") => {
                response["checks"]["nodes"][1]["conclusion"] = json!("SKIPPED");
                record("fixture", "one skipped check on first page");
            }
            _ => {}
        }
    }

    if std::env::var_os("GHO_FRONTEND_VIEWER_SCROLL_FIXTURE").is_some() {
        match read.resource {
            Resource::Summary => response["changedFiles"] = json!(73),
            Resource::Files => {
                response["changedFiles"] = json!(73);
                if read.after.is_some()
                    && let Some(nodes) = response["files"]["nodes"].as_array_mut()
                {
                    nodes.extend((1..=70).map(|index| {
                        file(
                            &format!("Zoo/Reading/Fixture-{index:02}.swift"),
                            0,
                            0,
                            "VIEWED",
                        )
                    }));
                }
            }
            _ => {}
        }
    }
    if std::env::var_os("GHO_FRONTEND_FILE_HEADER_FIXTURE").is_some()
        && read.resource == Resource::Files
    {
        if read.after.is_none() {
            response["files"]["nodes"][0]["additions"] = json!(1234);
            response["files"]["nodes"][0]["deletions"] = json!(1);
            response["files"]["nodes"][1] = file(
                "Tests/BranchCache/Fixtures/RepeatedReconnect/PreviouslyPersistedSnapshots/BranchCacheCompatibilityRegressionTests.swift",
                0,
                2048,
                "VIEWED",
            );
        } else {
            response["files"]["nodes"][0]["additions"] = json!(1);
        }
    }
    if ALL_VIEWED.get()
        && let Some(nodes) = response["files"]["nodes"].as_array_mut()
    {
        for node in nodes {
            node["viewerViewedState"] = json!("VIEWED");
        }
    }
    if NO_PATCHES.get() && read.resource == Resource::Patch {
        // GitHub sends no text patch for a binary or a very large file.
        let patches = json!([{"filename":"Sources/Branches.swift","sha":"file-1"}]);
        response["bytes"] = json!(pull_request_feature_core::fixture::base64(
            patches.to_string().as_bytes()
        ));
    }
    if REVISED.get() {
        match read.resource {
            Resource::Summary | Resource::Files | Resource::Checks => {
                response["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
                if read.resource == Resource::Checks {
                    response["actionsReference"]["head"] = response["headRefOid"].clone();
                    if read.after.is_none() {
                        response["checks"]["nodes"][0]["name"] = json!("New head check");
                    }
                }
            }
            Resource::FileThreads => response = page(Vec::new(), None),
            _ => {}
        }
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(if slow {
                4_000
            } else if read.after.is_some() {
                220
            } else {
                75
            }))
            .await;
        let result = if let Some(refused) = refused {
            Err(refused)
        } else if fail {
            record("fixture", "checks refresh failed");
            Err(BackendFailure::Request {
                status: Some(503),
                message: "Synthetic checks service unavailable".into(),
            })
        } else {
            Ok(response)
        };
        cx.update(|cx| complete(id, read, result, cx));
    })
    .detach();
}

pub(super) fn actions(window: u64, request: super::Request, cx: &mut App) {
    let wire = request.wire();
    let target = &wire["read"]["_0"]["actionsFeature"]["_0"]["details"]["target"];
    let job = target["job"]["id"].as_u64();
    let payload = json!({
        "_0":{"address":{"owner":"octo-labs","repository":"workbench","number":42}},
        "_1":{"runID":918,"runAttempt":if job.is_some() {3} else {2},"runStatus":"completed","runConclusion":"failure",
            "jobID":job,"jobAttempt":job.map(|_| 2),"jobStatus":"completed","jobConclusion":"failure",
            "jobSummary":job.map(|_| json!({"name":"Integration tests","startedAt":819124500.0,
                "completedAt":819124545.0,"failedStep":"Run integration tests"}))}
    });
    eprintln!("viewer Action details target {target}");
    super::actions::complete(window, &request, Ok(payload), cx);
}

use pull_request_feature_core::fixture::{file, page, response};
