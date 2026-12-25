use super::{
    Windows, complete, handle, native, route,
    state::{Read, Resource},
    update,
};
use gpui::App;
use platform_composition_core::viewer::Section;
use serde_json::json;
use std::time::Duration;

thread_local! {
    static REVISED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(in crate::viewer) fn record(kind: &str, value: &str) {
    eprintln!("viewer {kind} {value}");
}

pub(crate) fn command(composition: &crate::Composition, line: &str, cx: &mut App) -> bool {
    if super::review_fixture::command(composition, line, cx) {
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
    match line {
        "viewer-scroll-end" => with_last(&ids, cx, |id, _| native::fixture_scroll_end(id)),
        "viewer-arm-footer-menu" => {
            with_last(&ids, cx, |id, _| native::fixture_arm_footer_menu(id))
        }
        "viewer-clear-search" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, true, None))
        }
        "viewer-all-extensions" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, false, None))
        }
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
        "viewer-report" => {
            record("window-count", &ids.len().to_string());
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
        "viewer-refresh" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.refresh())
        }),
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
            let _ = view.update(cx, |_, window, _| {
                crate::fixture::capture_window(window, path)
            });
        }),
        "viewer-checks" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Checks))
        }),
        "viewer-files" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Files))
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
    if REVISED.get() {
        match read.resource {
            Resource::Summary | Resource::Files | Resource::Checks => {
                response["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
                if read.resource == Resource::Checks {
                    response["actionsReference"]["head"] = response["headRefOid"].clone();
                }
            }
            Resource::FileThreads => response = page(Vec::new(), None),
            _ => {}
        }
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(if read.after.is_some() {
                220
            } else {
                75
            }))
            .await;
        cx.update(|cx| complete(id, read, Ok(response), cx));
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
