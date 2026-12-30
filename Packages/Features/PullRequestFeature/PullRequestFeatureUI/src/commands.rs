use crate::{Viewer, host::NativeHost};
use gh_design_system::{TextFieldHandle, TextFieldModel};
use gh_models::dashboard::BackendFailure;
use gh_presentation::menu::Menu;
use gpui::{App, Bounds, Global, Pixels, Window, WindowHandle};
use pull_request_feature_core::{actions::Request, review::LifecycleChange};
use std::{cmp::Ordering, rc::Rc};

pub type RouteLink = Rc<dyn Fn(&str, &mut App)>;
pub type Drive = Rc<dyn Fn(u64, &mut App)>;
pub type ChangeLifecycle = Rc<dyn Fn(u64, LifecycleChange, &mut App)>;
pub type ResolveThread = Rc<dyn Fn(u64, &str, &mut App)>;
pub type React = Rc<dyn Fn(u64, &str, &str, &mut App)>;
pub type ResumeReview = Rc<dyn Fn(u64, &mut App)>;
pub type OpenBrowser = Rc<dyn Fn(&str, &App)>;
pub type ReadActions = Rc<dyn Fn(u64, Request, &mut App)>;

pub type SheetAction = Rc<dyn Fn(u64, u64, serde_json::Value, &mut App)>;
pub type SubmitPicker = Rc<dyn Fn(u64, &mut App)>;
/// Mounts an AppKit text field. The callback receives each edit.
pub type MountTextField = fn(
    &TextFieldModel,
    Box<dyn Fn(String, &mut App)>,
    &mut Window,
    &mut App,
) -> Option<Box<dyn TextFieldHandle>>;

pub type ShowMenu =
    fn(&Menu, Bounds<Pixels>, &mut Window, Box<dyn FnOnce(Option<String>, &mut App)>, &mut App);

pub struct Commands {
    pub handle: fn(u64, &App) -> Option<WindowHandle<Viewer>>,
    pub drive: Drive,
    pub open_browser: OpenBrowser,
    /// Opens a link of a body: a pull request in the app, the rest in the browser.
    pub open_link: RouteLink,
    pub open_review: fn(u64, &mut App),
    pub resume_review: ResumeReview,
    pub change_lifecycle: ChangeLifecycle,
    pub resolve_thread: ResolveThread,
    /// Adds or removes a reaction of the person: the window, the comment and the content.
    pub react: React,
    /// Deletes a comment, after the person said yes.
    pub delete_comment: ResolveThread,
    /// Changes the title: the window, the new title and the title that was shown.
    pub rename: React,
    pub read_actions: ReadActions,
    pub appearance: fn() -> (bool, bool),
    pub compare_names: fn(&str, &str) -> Ordering,
    pub show_menu: ShowMenu,
    pub mount_text_field: MountTextField,
    pub set_viewed: ResolveThread,
    /// Changes a task box: the viewer, then `number:checked:comment`.
    pub set_task: ResolveThread,
    /// Comments on lines of the patch text that the view shows.
    pub line_comment: fn(u64, pull_request_feature_core::review::Selection, &str, &mut App),
    pub submit_picker: SubmitPicker,
    /// An action of the comment sheet: the generation of the draft, and what happens.
    pub sheet_action: SheetAction,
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
        let drive = commands(cx).drive.clone();
        drive(id, cx);
    }
}

pub fn change_lifecycle(id: u64, change: LifecycleChange, cx: &mut App) {
    let change_lifecycle = commands(cx).change_lifecycle.clone();
    change_lifecycle(id, change, cx);
}

pub fn delete_comment(id: u64, comment: &str, cx: &mut App) {
    let delete = commands(cx).delete_comment.clone();
    delete(id, comment, cx);
}

pub fn react(id: u64, comment: &str, content: &str, cx: &mut App) {
    let react = commands(cx).react.clone();
    react(id, comment, content, cx);
}

pub fn resolve_thread(id: u64, thread: &str, cx: &mut App) {
    let resolve_thread = commands(cx).resolve_thread.clone();
    resolve_thread(id, thread, cx);
}

pub fn set_task(id: u64, task: &str, cx: &mut App) {
    let set_task = commands(cx).set_task.clone();
    set_task(id, task, cx);
}

pub fn open_link(url: &str, cx: &mut App) {
    let open_link = commands(cx).open_link.clone();
    open_link(url, cx);
}

pub fn open_browser(url: &str, cx: &App) {
    (commands(cx).open_browser)(url, cx);
}

pub fn read_actions(id: u64, request: Request, cx: &mut App) {
    let read_actions = commands(cx).read_actions.clone();
    read_actions(id, request, cx);
}
