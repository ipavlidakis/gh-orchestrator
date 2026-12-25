use crate::{Viewer, host::NativeHost};
use gh_design_system::Palette;
use gh_models::{
    checks::{CheckEntry, CheckStatus},
    dashboard::BackendFailure,
};
use gpui::{App, Div, Global, WindowHandle};
use pull_request_feature_core::actions::Request;
use std::cmp::Ordering;

pub struct Commands {
    pub handle: fn(u64, &App) -> Option<WindowHandle<Viewer>>,
    pub drive: fn(u64, &mut App),
    pub open_browser: fn(&str, &App),
    pub open_review: fn(u64, &mut App),
    pub resume_review: fn(u64, &mut App),
    pub read_actions: fn(u64, Request, &mut App),
    pub appearance: fn() -> (bool, bool),
    pub compare_names: fn(&str, &str) -> Ordering,
    pub status_line: fn(CheckStatus, String, Palette) -> Div,
    pub check_row: fn((&'static str, usize), &CheckEntry, Palette) -> Div,
    pub incomplete: fn(Palette) -> Div,
    pub stale: fn(Palette) -> Div,
    pub failure: fn(&BackendFailure) -> String,
    pub native_host: NativeHost,
}

impl Global for Commands {}

pub fn commands(cx: &App) -> &Commands {
    cx.global::<Commands>()
}

pub fn handle(id: u64, cx: &App) -> Option<WindowHandle<Viewer>> {
    (commands(cx).handle)(id, cx)
}

pub fn update(id: u64, cx: &mut App, action: impl FnOnce(&mut Viewer)) {
    if let Some(handle) = handle(id, cx) {
        handle
            .update(cx, |view, _, cx| {
                action(view);
                cx.notify();
            })
            .ok();
        (commands(cx).drive)(id, cx);
    }
}

pub fn open_browser(url: &str, cx: &App) {
    (commands(cx).open_browser)(url, cx);
}

pub fn read_actions(id: u64, request: Request, cx: &mut App) {
    (commands(cx).read_actions)(id, request, cx);
}
