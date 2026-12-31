//! The viewer of a system without the macOS services. GPUI draws all of it.

use crate::AppWindow;
use gh_design_system::{GpuiControls, TextFieldHandle, TextFieldModel, TextFieldPort};
use gpui::{App, Context, Window};
use pull_request_feature_ui::{
    Viewer,
    host::{NativeHost, drawn_host},
};

pub(super) fn host() -> NativeHost {
    NativeHost {
        frame: |content, title, window| {
            crate::platform::frame(content, &AppWindow::Viewer(title), window)
        },
        load_avatar: super::pictures::load,
        load_image: super::pictures::load_image,
        digest: |path| crate::platform::shell().path_digest(path),
        ..drawn_host()
    }
}

pub(super) fn mount_text_field(
    model: &TextFieldModel,
    edited: super::Edited,
    window: &mut Window,
    cx: &mut App,
) -> Option<Box<dyn TextFieldHandle>> {
    let edited = std::rc::Rc::new(edited);
    let edited = Box::new(move |value: String| {
        let edited = edited.clone();
        // GPUI calls this from its input handler.
        crate::platform::later(move |cx| edited(value, cx));
    });
    GpuiControls.mount_text_field(model, edited, window, cx)
}

pub(super) fn install(_: &crate::Composition, _: &Window, _: u64) {}

pub(super) fn retire(_: &Window, _: u64) {}

/// The drawn frame titles its window as it draws.
pub(super) fn keep_title(_: &mut Window, _: &mut Context<Viewer>) {}

pub(super) fn show(window: &Window) {
    window.activate_window();
}
