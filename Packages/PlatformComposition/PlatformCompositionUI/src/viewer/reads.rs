//! Sends the reads of a viewer to the backend and completes them.

#[cfg(feature = "render-fixture")]
use super::fixture;
use super::{Transport, Windows, handle, open_browser};
use crate::backend;
use gh_backend::viewer as wire;
use gpui::App;
use platform_composition_core::dashboard::BackendFailure;
use pull_request_feature_core::{actions::Request, state::Read};
use pull_request_feature_ui::{actions, commands::update};

pub(super) fn drive(composition: &crate::Composition, id: u64, cx: &mut App) {
    let Some(handle) = handle(id, cx) else { return };
    let ended = handle.read_with(cx, |viewer, _| viewer.state.ended);
    if ended.unwrap_or(true) {
        return;
    }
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
            Transport::Ended => {}
            #[cfg(feature = "render-fixture")]
            Transport::Fixture => fixture::submit(id, read, cx),
        }
    }
}

pub(super) fn complete(
    id: u64,
    read: Read,
    result: Result<serde_json::Value, BackendFailure>,
    cx: &mut App,
) {
    update(id, cx, move |viewer| viewer.state.complete(read, result));
}

pub(super) fn read_actions(
    composition: &crate::Composition,
    id: u64,
    request: Request,
    cx: &mut App,
) {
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
        Transport::Ended => actions::complete(id, &request, Err(BackendFailure::Unavailable), cx),
        #[cfg(feature = "render-fixture")]
        Transport::Fixture => fixture::actions(id, request, cx),
    }
}
