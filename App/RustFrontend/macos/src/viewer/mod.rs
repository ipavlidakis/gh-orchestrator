#[cfg(feature = "render-fixture")]
pub(super) mod fixture;
mod native;
#[cfg(feature = "render-fixture")]
mod review_fixture;
mod review_flow;
use gh_backend::viewer as wire;

use crate::{Shell, backend, platform, sync_settings_visibility, window_options};
use gh_rust_frontend::{
    dashboard::{Authority, BackendFailure},
    frontend::BackendStatus,
    settings::OpenDestination,
    viewer::Link,
};
use gpui::{App, AppContext, Global, WindowHandle, WindowId, px, size};
use pull_request_feature_core::{actions::Request, review, state};
use pull_request_feature_ui::{
    Viewer, actions,
    commands::{Commands, update},
};
use state::{Read, State};
use std::collections::BTreeMap;

enum Transport {
    Scoped(backend::ViewerScope),
    #[cfg(feature = "render-fixture")]
    Fixture,
}

struct Entry {
    id: u64,
    transport: Transport,
    handle: Option<WindowHandle<Viewer>>,
    pending: Vec<Link>,
}

#[derive(Default)]
struct Windows {
    entries: BTreeMap<String, Entry>,
    authority: Option<Authority>,
    serial: u64,
    startup: Vec<Link>,
}

impl Global for Windows {}

pub(super) fn install(cx: &mut App) {
    cx.set_global(Windows::default());
    cx.set_global(Commands {
        handle,
        drive,
        open_browser,
        open_review: review_flow::open_review,
        resume_review: review_flow::resume,
        read_actions,
        appearance: platform::appearance,
        compare_names: platform::compare_names,
        status_line: checks_feature_ui::status_line,
        check_row: |id, entry, palette| {
            checks_feature_ui::check_row(id, entry, palette, |url, cx| open_browser(url, cx))
        },
        incomplete: checks_feature_ui::incomplete,
        stale: checks_feature_ui::stale,
        failure: crate::failure::failure,
        native_host: pull_request_feature_macos::HOST,
    });
    cx.on_window_closed(closed).detach();
}

pub(super) fn window_count(cx: &mut App) -> usize {
    let handles: Vec<_> = cx
        .global::<Windows>()
        .entries
        .values()
        .filter_map(|entry| entry.handle)
        .collect();
    handles
        .into_iter()
        .filter(|handle| {
            handle
                .update(cx, |_, window, _| platform::visible(window))
                .unwrap_or(false)
        })
        .count()
}

fn key(link: &Link) -> String {
    format!("{}:{}", link.address.repository.id(), link.address.number)
}

pub(super) fn route(url: &str, cx: &mut App) {
    let link = (cx.global::<Shell>().frontend.settings().open_destination
        == OpenDestination::InApp)
        .then(|| Link::parse(url))
        .flatten();
    let Some(link) = link else {
        open_browser(url, cx);
        return;
    };
    #[cfg(feature = "render-fixture")]
    if cx.global::<Shell>().synthetic {
        open(link, cx);
        return;
    }
    match cx.global::<Shell>().frontend.backend_status() {
        BackendStatus::Ready(_) => open(link, cx),
        BackendStatus::Starting | BackendStatus::Reconnecting(_) => {
            let startup = &mut cx.global_mut::<Windows>().startup;
            if startup.len() < 16 {
                startup.push(link);
            } else {
                open_browser(url, cx);
            }
        }
        _ => open_browser(url, cx),
    }
}

fn open(link: Link, cx: &mut App) {
    let key = key(&link);
    if let Some(entry) = cx.global_mut::<Windows>().entries.get_mut(&key) {
        if let Some(handle) = entry.handle {
            let id = entry.id;
            let handled = handle
                .update(cx, |view, window, cx| {
                    view.present(link.clone(), cx);
                    native::show(window);
                })
                .is_ok();
            if handled {
                drive(id, cx);
                return;
            }
            remove(&key, cx);
        } else {
            // A later open for the same PR applies after the asynchronous window
            // creation. Keep only the newest target.
            entry.pending.clear();
            entry.pending.push(link);
            return;
        }
    }

    let transport = match open_transport(&link, cx) {
        Some(transport) => transport,
        None => {
            open_browser(&link.original, cx);
            return;
        }
    };
    let title = format!(
        "{} #{}",
        link.address.repository.full_name(),
        link.address.number
    );
    let mut options = window_options(Some(&title), 1180., 820., cx);
    options.window_min_size = Some(size(px(860.), px(600.)));
    let windows = cx.global_mut::<Windows>();
    windows.serial += 1;
    let id = windows.serial;
    windows.entries.insert(
        key.clone(),
        Entry {
            id,
            transport,
            handle: None,
            pending: Vec::new(),
        },
    );
    let original = link.original.clone();
    let host = cx.global::<Commands>().native_host;
    let pending = cx.open_window(options, move |window, cx| {
        native::install(window, id);
        cx.new(|cx| {
            let viewer = Viewer::new(
                id,
                State::new(link),
                cx.focus_handle(),
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
                host,
            );
            viewer.install_focus(window, cx);
            viewer
        })
    });
    cx.spawn(async move |cx| {
        let handle = pending.await.ok();
        cx.update(|cx| attach(&key, id, handle, &original, cx));
    })
    .detach();
}

fn open_transport(link: &Link, cx: &App) -> Option<Transport> {
    #[cfg(feature = "render-fixture")]
    if cx.global::<Shell>().synthetic {
        return Some(Transport::Fixture);
    }
    backend::open_viewer(&link.address, cx).map(Transport::Scoped)
}

fn attach(key: &str, id: u64, handle: Option<WindowHandle<Viewer>>, original: &str, cx: &mut App) {
    let Some(entry) = cx
        .global_mut::<Windows>()
        .entries
        .get_mut(key)
        .filter(|entry| entry.id == id)
    else {
        if let Some(handle) = handle {
            handle
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        }
        return;
    };
    let Some(handle) = handle else {
        let url = entry
            .pending
            .last()
            .map_or_else(|| original.to_owned(), |link| link.original.clone());
        remove(key, cx);
        open_browser(&url, cx);
        return;
    };
    entry.handle = Some(handle);
    let pending = entry.pending.pop();
    handle
        .update(cx, |viewer, window, cx| {
            if let Some(link) = pending {
                viewer.present(link, cx);
            }
            viewer.focus(window, cx);
            native::show(window);
        })
        .ok();
    sync_settings_visibility(cx);
    drive(id, cx);
}

fn closed(cx: &mut App, window: WindowId) {
    let key = cx
        .global::<Windows>()
        .entries
        .iter()
        .find_map(|(key, entry)| {
            entry
                .handle
                .filter(|handle| handle.window_id() == window)
                .map(|_| key.clone())
        });
    if let Some(key) = key {
        remove(&key, cx);
        sync_settings_visibility(cx);
    }
}

fn remove(key: &str, cx: &mut App) {
    if let Some(entry) = cx.global_mut::<Windows>().entries.remove(key) {
        match entry.transport {
            Transport::Scoped(scope) => backend::close_viewer(scope, cx),
            #[cfg(feature = "render-fixture")]
            Transport::Fixture => {}
        }
    }
}

pub(super) fn session_changed(cx: &mut App) {
    #[cfg(feature = "render-fixture")]
    if cx.global::<Shell>().synthetic {
        return;
    }
    let status = cx.global::<Shell>().frontend.backend_status().clone();
    let authority = match status {
        BackendStatus::Ready(authority) | BackendStatus::Reconnecting(authority) => Some(authority),
        _ => None,
    };
    let windows = cx.global_mut::<Windows>();
    if windows.authority != authority {
        windows.authority = authority;
        let entries = std::mem::take(&mut windows.entries);
        for (_, entry) in entries {
            if let Some(handle) = entry.handle {
                handle
                    .update(cx, |viewer, window, _| {
                        native::retire(window, viewer.id);
                        window.remove_window();
                    })
                    .ok();
            }
            match entry.transport {
                Transport::Scoped(scope) => backend::close_viewer(scope, cx),
                #[cfg(feature = "render-fixture")]
                Transport::Fixture => {}
            }
        }
        sync_settings_visibility(cx);
    }
    if !matches!(
        status,
        BackendStatus::Starting | BackendStatus::Reconnecting(_)
    ) {
        let links = std::mem::take(&mut cx.global_mut::<Windows>().startup);
        for link in links {
            if matches!(status, BackendStatus::Ready(_)) {
                open(link, cx);
            } else {
                open_browser(&link.original, cx);
            }
        }
    }
}

fn handle(id: u64, cx: &App) -> Option<WindowHandle<Viewer>> {
    cx.global::<Windows>()
        .entries
        .values()
        .find(|entry| entry.id == id)?
        .handle
}

fn open_browser(url: &str, _cx: &App) {
    #[cfg(feature = "render-fixture")]
    if _cx.global::<Shell>().synthetic {
        fixture::record("browser", url);
        return;
    }
    platform::open_url(url);
}

fn drive(id: u64, cx: &mut App) {
    let Some(handle) = handle(id, cx) else { return };
    let Ok((fallback, reads, address)) = handle.update(cx, |viewer, _, cx| {
        let fallback = viewer.resolve_link();
        let reads = viewer.state.drain();
        cx.notify();
        (fallback, reads, viewer.state.link.address.clone())
    }) else {
        return;
    };
    if let Some(url) = fallback {
        open_browser(&url, cx);
    }
    for read in reads {
        let (tag, fields) = read.operation();
        let command = wire::request(&address, tag, fields);
        let active = cx.global::<Windows>();
        let Some(entry) = active.entries.values().find(|entry| entry.id == id) else {
            return;
        };
        match &entry.transport {
            Transport::Scoped(scope) => {
                let Some(authority) = active.authority else {
                    return;
                };
                let scope = *scope;
                let pending = read.clone();
                if !backend::read_viewer(
                    &scope,
                    authority,
                    command,
                    tag,
                    move |result, cx| {
                        complete(id, pending.clone(), result, cx);
                    },
                    cx,
                ) {
                    cx.defer(move |cx| complete(id, read, Err(BackendFailure::Unavailable), cx));
                }
            }
            #[cfg(feature = "render-fixture")]
            Transport::Fixture => fixture::submit(id, read, cx),
        }
    }
}

fn complete(id: u64, read: Read, result: Result<serde_json::Value, BackendFailure>, cx: &mut App) {
    update(id, cx, move |viewer| viewer.state.complete(read, result));
}

fn read_actions(id: u64, request: Request, cx: &mut App) {
    let active = cx.global::<Windows>();
    let Some(entry) = active.entries.values().find(|entry| entry.id == id) else {
        return;
    };
    match &entry.transport {
        Transport::Scoped(scope) => {
            let Some(authority) = active.authority else {
                return;
            };
            let scope = *scope;
            let pending = request.clone();
            if !backend::read_viewer_actions(
                &scope,
                authority,
                request.wire(),
                move |result, cx| {
                    actions::complete(id, &pending, result, cx);
                },
                cx,
            ) {
                actions::complete(id, &request, Err(BackendFailure::Unavailable), cx);
            }
        }
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => fixture::actions(id, request, cx),
    }
}
