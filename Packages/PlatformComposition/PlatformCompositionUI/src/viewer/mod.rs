#[cfg(all(feature = "render-fixture", feature = "native-diff-trial"))]
mod diff_trial;
#[cfg(feature = "render-fixture")]
pub(super) mod fixture;
#[cfg(feature = "render-fixture")]
mod merge_fixture;
#[cfg(feature = "render-fixture")]
mod metadata_fixture;
mod native;
mod review_check;
#[cfg(feature = "render-fixture")]
mod review_data;
#[cfg(feature = "render-fixture")]
mod review_fixture;
mod review_flow;
mod viewed;
use gh_backend::viewer as wire;

use crate::{backend, platform, sync_settings_visibility, window_options};
use gpui::{App, AppContext, Global, WindowHandle, WindowId, px, size};
use platform_composition_core::{
    dashboard::{Authority, BackendFailure},
    frontend::BackendStatus,
    settings::OpenDestination,
    viewer::Link,
};
use pull_request_feature_core::{actions::Request, review, state};
use pull_request_feature_ui::{
    Viewer, actions,
    commands::{Commands, update},
};
use state::{Read, State};
use std::{collections::BTreeMap, rc::Rc};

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

pub(super) fn install(composition: &crate::Composition, cx: &mut App) {
    cx.set_global(Windows::default());
    let drive_state = Rc::downgrade(composition);
    let browser_state = Rc::downgrade(composition);
    let actions_state = Rc::downgrade(composition);
    let lifecycle_state = Rc::downgrade(composition);
    let picker_state = Rc::downgrade(composition);
    let resolve_state = Rc::downgrade(composition);
    let close_state = Rc::downgrade(composition);
    cx.set_global(Commands {
        handle,
        drive: Rc::new(move |id, cx| {
            if let Some(composition) = drive_state.upgrade() {
                drive(&composition, id, cx);
            }
        }),
        open_browser: Rc::new(move |url, cx| {
            if let Some(composition) = browser_state.upgrade() {
                open_browser(&composition, url, cx);
            }
        }),
        open_review: review_flow::open_review,
        resume_review: review_flow::resume,
        change_lifecycle: Rc::new(move |id, change, cx| {
            if let Some(composition) = lifecycle_state.upgrade() {
                review_flow::change_lifecycle(&composition, id, change, cx);
            }
        }),
        resolve_thread: Rc::new(move |id, thread, cx| {
            if let Some(composition) = resolve_state.upgrade() {
                review_flow::resolve_thread(&composition, id, thread, cx);
            }
        }),
        #[cfg(feature = "native-diff-trial")]
        set_viewed: viewed::command(composition),
        #[cfg(feature = "native-diff-trial")]
        line_comment: review_flow::line_comment,
        read_actions: Rc::new(move |id, request, cx| {
            if let Some(composition) = actions_state.upgrade() {
                read_actions(&composition, id, request, cx);
            }
        }),
        appearance: platform::appearance,
        compare_names: platform::compare_names,
        show_menu: |model, anchor, window, completion, _cx| {
            #[cfg(feature = "render-fixture")]
            if std::env::var_os("GHO_FRONTEND_VIEWER_MENU_FIXTURE").is_some() {
                fixture::show_menu(model, anchor, window, completion, _cx);
                return;
            }
            use gh_design_system::MenuPort;
            gh_design_system_macos::NativeControls.show_menu(
                model,
                anchor,
                window,
                Box::new(move |choice| platform::update(|cx| completion(choice, cx))),
            );
        },
        mount_text_field: |model, edited, window, cx| {
            use gh_design_system::TextFieldPort;
            let edited = Rc::new(edited);
            let edited = Box::new(move |value: String| {
                let edited = edited.clone();
                platform::update(move |cx| edited(value, cx));
            });
            gh_design_system_macos::NativeControls.mount_text_field(model, edited, window, cx)
        },
        submit_picker: Rc::new(move |id, cx| {
            if let Some(composition) = picker_state.upgrade() {
                review_flow::begin(&composition, id, cx, State::submit_picker);
            }
        }),
        failure: crate::failure::viewer_failure,
        native_host: pull_request_feature_macos::host(native::relative_time),
    });
    cx.on_window_closed(move |cx, window| {
        if let Some(composition) = close_state.upgrade() {
            closed(&composition, cx, window);
        }
    })
    .detach();
}

fn handles(cx: &App) -> Vec<WindowHandle<Viewer>> {
    let entries = cx.global::<Windows>().entries.values();
    entries.filter_map(|entry| entry.handle).collect()
}

pub(super) fn refresh_appearance(cx: &mut App) {
    for handle in handles(cx) {
        let _ = handle.update(cx, |_, _, cx| cx.notify());
    }
}

pub(super) fn window_count(cx: &mut App) -> usize {
    handles(cx)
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

pub(super) fn route(composition: &crate::Composition, url: &str, cx: &mut App) {
    let link = (composition.borrow().frontend.settings().open_destination
        == OpenDestination::InApp)
        .then(|| Link::parse(url))
        .flatten();
    let Some(link) = link else {
        open_browser(composition, url, cx);
        return;
    };
    #[cfg(feature = "render-fixture")]
    if composition.borrow().synthetic {
        open(composition, link, cx);
        return;
    }
    let status = composition.borrow().frontend.backend_status().clone();
    match status {
        BackendStatus::Ready(_) => open(composition, link, cx),
        BackendStatus::Starting | BackendStatus::Reconnecting(_) => {
            let startup = &mut cx.global_mut::<Windows>().startup;
            if startup.len() < 16 {
                startup.push(link);
            } else {
                open_browser(composition, url, cx);
            }
        }
        _ => open_browser(composition, url, cx),
    }
}

fn open(composition: &crate::Composition, link: Link, cx: &mut App) {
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
                drive(composition, id, cx);
                return;
            }
            remove(composition, &key, cx);
        } else {
            // A later open for the same PR applies after the asynchronous window
            // creation. Keep only the newest target.
            entry.pending.clear();
            entry.pending.push(link);
            return;
        }
    }

    let transport = match open_transport(composition, &link, cx) {
        Some(transport) => transport,
        None => {
            open_browser(composition, &link.original, cx);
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
    #[cfg(all(feature = "render-fixture", feature = "native-diff-trial"))]
    diff_trial::all_frames(&mut options);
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
    let window_composition = composition.clone();
    let pending = cx.open_window(options, move |window, cx| {
        crate::platform::observe_appearance(window);
        native::install(&window_composition, window, id);
        cx.new(|cx| {
            let mut state = State::new(link);
            state.viewer = window_composition.borrow().account.clone();
            let viewer = Viewer::new(
                id,
                state,
                cx.focus_handle(),
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
                host,
            );
            viewer.install_focus(window, cx);
            viewer
        })
    });
    let composition = composition.clone();
    cx.spawn(async move |cx| {
        let handle = pending.await.ok();
        cx.update(|cx| attach(&composition, &key, id, handle, &original, cx));
    })
    .detach();
}

fn open_transport(composition: &crate::Composition, link: &Link, cx: &App) -> Option<Transport> {
    #[cfg(feature = "render-fixture")]
    if composition.borrow().synthetic {
        return Some(Transport::Fixture);
    }
    backend::open_viewer(composition, &link.address, cx).map(Transport::Scoped)
}

fn attach(
    composition: &crate::Composition,
    key: &str,
    id: u64,
    handle: Option<WindowHandle<Viewer>>,
    original: &str,
    cx: &mut App,
) {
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
        remove(composition, key, cx);
        open_browser(composition, &url, cx);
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
    sync_settings_visibility(composition, cx);
    drive(composition, id, cx);
}

fn closed(composition: &crate::Composition, cx: &mut App, window: WindowId) {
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
        remove(composition, &key, cx);
        sync_settings_visibility(composition, cx);
    }
}

fn remove(composition: &crate::Composition, key: &str, cx: &mut App) {
    if let Some(entry) = cx.global_mut::<Windows>().entries.remove(key) {
        match entry.transport {
            Transport::Scoped(scope) => backend::close_viewer(composition, scope, cx),
            #[cfg(feature = "render-fixture")]
            Transport::Fixture => {}
        }
    }
}

pub(super) fn session_changed(composition: &crate::Composition, cx: &mut App) {
    #[cfg(feature = "render-fixture")]
    if composition.borrow().synthetic {
        return;
    }
    let status = composition.borrow().frontend.backend_status().clone();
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
                Transport::Scoped(scope) => backend::close_viewer(composition, scope, cx),
                #[cfg(feature = "render-fixture")]
                Transport::Fixture => {}
            }
        }
        sync_settings_visibility(composition, cx);
    }
    if !matches!(
        status,
        BackendStatus::Starting | BackendStatus::Reconnecting(_)
    ) {
        let links = std::mem::take(&mut cx.global_mut::<Windows>().startup);
        for link in links {
            if matches!(status, BackendStatus::Ready(_)) {
                open(composition, link, cx);
            } else {
                open_browser(composition, &link.original, cx);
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

fn open_browser(_composition: &crate::Composition, url: &str, _cx: &App) {
    #[cfg(feature = "render-fixture")]
    if _composition.borrow().synthetic {
        fixture::record("browser", url);
        return;
    }
    platform::open_url(url);
}

fn drive(composition: &crate::Composition, id: u64, cx: &mut App) {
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
        open_browser(composition, &url, cx);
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
                    composition,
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

fn read_actions(composition: &crate::Composition, id: u64, request: Request, cx: &mut App) {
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
                composition,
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
