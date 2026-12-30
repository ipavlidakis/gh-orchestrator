#[cfg(feature = "render-fixture")]
mod diff_fixture;
#[cfg(feature = "render-fixture")]
pub(super) mod fixture;
#[cfg(feature = "render-fixture")]
mod merge_fixture;
#[cfg(feature = "render-fixture")]
mod metadata_fixture;
// A system without the macOS services draws the viewer itself.
#[cfg_attr(not(target_os = "macos"), path = "drawn.rs")]
mod native;
// A test of any system can draw a viewer with the loader of pictures.
#[cfg(any(test, not(target_os = "macos")))]
mod pictures;
mod reads;
// Only the review sheet of macOS starts these writes. The drawn viewer is read-only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod review_check;
#[cfg(feature = "render-fixture")]
mod review_data;
#[cfg(feature = "render-fixture")]
mod review_fixture;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod review_flow;
mod viewed;
use crate::{AppWindow, backend, platform, sync_settings_visibility, window_options};
use gh_backend::viewer as wire;
use gpui::{App, AppContext, Global, WindowHandle, WindowId, px, size};
#[cfg(feature = "render-fixture")]
use platform_composition_core::dashboard::BackendFailure;
use platform_composition_core::{
    dashboard::Authority, frontend::BackendStatus, settings::OpenDestination, viewer::Link,
};
#[cfg(feature = "render-fixture")]
use pull_request_feature_core::actions::Request;
use pull_request_feature_core::{review, state};
#[cfg(feature = "render-fixture")]
use pull_request_feature_ui::actions;
use pull_request_feature_ui::{
    Viewer,
    commands::{Commands, update},
};
#[cfg(feature = "render-fixture")]
use reads::complete;
use reads::{drive, read_actions};
use state::State;
use std::{collections::BTreeMap, rc::Rc};

/// What a text field calls for each edit.
type Edited = Box<dyn Fn(String, &mut App)>;

enum Transport {
    Scoped(backend::ViewerScope),
    /// The session is over. The window stays for its draft and sends nothing.
    Ended,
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
    let sheet_state = Rc::downgrade(composition);
    let resolve_state = Rc::downgrade(composition);
    let react_state = Rc::downgrade(composition);
    let resume_state = Rc::downgrade(composition);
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
        open_link: review_flow::link_command(composition),
        open_review: review_flow::open_review,
        resume_review: Rc::new(move |id, cx| {
            if let Some(composition) = resume_state.upgrade() {
                review_flow::resume(&composition, id, cx);
            }
        }),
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
        react: Rc::new(move |id, comment, content, cx| {
            if let Some(composition) = react_state.upgrade() {
                review_flow::react(&composition, id, comment, content, cx);
            }
        }),
        set_viewed: viewed::command(composition),
        set_task: review_flow::task_command(composition),
        line_comment: review_flow::line_comment,
        read_actions: Rc::new(move |id, request, cx| {
            if let Some(composition) = actions_state.upgrade() {
                read_actions(&composition, id, request, cx);
            }
        }),
        appearance: platform::appearance,
        compare_names: platform::compare_names,
        show_menu: |model, anchor, window, completion, cx| {
            #[cfg(feature = "render-fixture")]
            if std::env::var_os("GHO_FRONTEND_VIEWER_MENU_FIXTURE").is_some() {
                fixture::show_menu(model, anchor, window, completion, cx);
                return;
            }
            platform::shell().menu_port().show_menu(
                model,
                anchor,
                window,
                cx,
                // A drawn menu calls this while it closes.
                Box::new(move |choice| platform::later(|cx| completion(choice, cx))),
            );
        },
        mount_text_field: native::mount_text_field,
        sheet_action: Rc::new(move |id, generation, value, cx| {
            if let Some(composition) = sheet_state.upgrade() {
                review_flow::sheet_action(&composition, id, generation, &value, cx);
            }
        }),
        submit_picker: Rc::new(move |id, cx| {
            if let Some(composition) = picker_state.upgrade() {
                review_flow::begin(&composition, id, cx, State::submit_picker);
            }
        }),
        failure: crate::failure::viewer_failure,
        native_host: native::host(),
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

/// Quits, after a yes if a viewer holds a draft. True means that the app quits now.
pub fn quit(cx: &mut App) -> bool {
    let drawn = cx.try_global::<Windows>().is_some() && cx.global::<Commands>().native_host.drawn;
    let windows = if drawn { handles(cx) } else { Vec::new() };
    pull_request_feature_ui::quit_unless_drafting(windows, cx)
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
    let title = pull_request_feature_core::state::State::new(link.clone()).window_title();
    let kind = AppWindow::Viewer(title.clone().into());
    let mut options = window_options(Some(&title), 1180., 820., cx);
    platform::shell().window_options(&mut options, &kind);
    options.window_min_size = Some(size(px(860.), px(600.)));
    #[cfg(feature = "render-fixture")]
    diff_fixture::all_frames(&mut options);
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
        platform::watch(window, &kind, cx);
        if host.drawn {
            pull_request_feature_ui::guard_window(window, cx);
        }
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
        close(composition, entry.transport, cx);
    }
}

/// Closes the scope of a viewer, if it still has one.
fn close(composition: &crate::Composition, transport: Transport, cx: &App) {
    match transport {
        Transport::Scoped(scope) => backend::close_viewer(composition, scope, cx),
        Transport::Ended => {}
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => {}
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
        // Only a drawn viewer loses its drafts with its window.
        let drawn = cx.global::<Commands>().native_host.drawn;
        for (key, entry) in entries {
            // Only a drawn viewer loses its drafts with its window.
            let entry = match drawn {
                true => match keep_drafting(composition, key, entry, cx) {
                    Some(entry) => entry,
                    None => continue,
                },
                false => entry,
            };
            if let Some(handle) = entry.handle {
                handle
                    .update(cx, |viewer, window, _| {
                        native::retire(window, viewer.id);
                        window.remove_window();
                    })
                    .ok();
            }
            close(composition, entry.transport, cx);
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

/// Keeps a viewer that holds a draft, with no scope and every change blocked, so that
/// nothing of it can go out under another account. Returns every other entry.
fn keep_drafting(
    composition: &crate::Composition,
    key: String,
    mut entry: Entry,
    cx: &mut App,
) -> Option<Entry> {
    let keeps = entry.handle.is_some_and(|handle| {
        handle
            .update(cx, |viewer, _, cx| viewer.end_session(cx))
            .unwrap_or(false)
    });
    if !keeps {
        return Some(entry);
    }
    // Under a key of its own, so that the pull request opens anew.
    let key = match entry.transport {
        Transport::Ended => key,
        _ => format!("ended:{}", entry.id),
    };
    let transport = std::mem::replace(&mut entry.transport, Transport::Ended);
    entry.pending.clear();
    cx.global_mut::<Windows>().entries.insert(key, entry);
    close(composition, transport, cx);
    None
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

#[cfg(test)]
mod quit_tests;
