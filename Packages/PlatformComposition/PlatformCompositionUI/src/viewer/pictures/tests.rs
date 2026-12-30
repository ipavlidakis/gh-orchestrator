//! A viewer asks for pictures while it draws. The loader must not borrow the
//! app at that time.

use super::{load, load_image};
use crate::{AppWindow, platform, shell::ShellHost};
use gh_backend::public_pictures::{NoPicture, Picture, PictureSource};
use gh_design_system::{GpuiMenus, IconSource, MenuPort, octicons::Octicons};
use gpui::{App, Global, TestAppContext, Window, WindowHandle};
use platform_composition_core::viewer::Link;
use pull_request_feature_core::{fixture, state::State};
use pull_request_feature_ui::{
    Viewer,
    commands::Commands,
    host::{NativeHost, drawn_host},
};
use std::{rc::Rc, sync::Arc};

const FACE: &str = "https://avatars.githubusercontent.com/u/1";

struct Faces;

impl PictureSource for Faces {
    fn image(&self, _: &str) -> Result<Picture, NoPicture> {
        Err(NoPicture::Failed)
    }
    fn avatar(&self, _: &str) -> Option<Vec<u8>> {
        // One transparent pixel.
        Some(
            b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\0\x01\0\0\x05\0\x01\r\n-\xb4\0\0\0\0IEND\xaeB`\x82"
                .to_vec(),
        )
    }
}

struct Shell;

impl ShellHost for Shell {
    fn icons(&self) -> &'static dyn IconSource {
        &Octicons
    }
    fn menu_port(&self) -> &'static dyn MenuPort {
        &GpuiMenus
    }
    fn install_menus(&self, _: Vec<gpui::Menu>, _: &mut App) {}
    fn install(&self, _: Box<dyn Fn(crate::WindowEvent)>) {}
    fn watch(&self, _: &Window, _: &AppWindow, _: &mut App) {}
    fn visible(&self, _: &Window) -> bool {
        true
    }
    fn show_dashboard(&self, _: &Window, show: bool, _: f32, _: bool) -> bool {
        show
    }
    fn resize_dashboard(&self, _: &mut Window, _: f32) {}
    fn show_settings(&self, _: &Window) {}
    fn activate_settings(&self, _: &Window) {}
    fn pictures(&self) -> Option<Arc<dyn PictureSource>> {
        Some(Arc::new(Faces))
    }
}

/// The open viewers, in the place of the registry of the app.
#[derive(Default)]
struct Shown(Vec<(u64, WindowHandle<Viewer>)>);

impl Global for Shown {}

fn commands(host: NativeHost) -> Commands {
    Commands {
        handle: |id, cx| {
            let shown = &cx.global::<Shown>().0;
            shown
                .iter()
                .find(|entry| entry.0 == id)
                .map(|entry| entry.1)
        },
        sheet_action: Rc::new(|_, _, _, _| {}),
        drive: Rc::new(|_, _| {}),
        open_browser: Rc::new(|_, _| {}),
        open_link: Rc::new(|_, _| {}),
        set_task: Rc::new(|_, _, _| {}),
        open_review: |_, _| {},
        resume_review: Rc::new(|_, _| {}),
        change_lifecycle: Rc::new(|_, _, _| {}),
        resolve_thread: Rc::new(|_, _, _| {}),
        react: Rc::new(|_, _, _, _| {}),
        delete_comment: Rc::new(|_, _, _| {}),
        rename: Rc::new(|_, _, _, _| {}),
        read_actions: Rc::new(|_, _, _| {}),
        appearance: || (false, true),
        compare_names: str::cmp,
        show_menu: |_, _, _, _, _| {},
        mount_text_field: |_, _, _, _| None,
        set_viewed: Rc::new(|_, _, _| {}),
        line_comment: |_, _, _, _| {},
        submit_picker: Rc::new(|_, _| {}),
        failure: |_| String::new(),
        native_host: host,
    }
}

/// A loaded pull request whose author has a picture.
fn state() -> State {
    let link = Link::parse("https://github.com/octo/repo/pull/1").expect("a link");
    let mut state = State::new(link);
    for read in state.drain() {
        let mut value = fixture::response(&read);
        if value.get("author").is_some() {
            value["author"]["avatarUrl"] = FACE.into();
        }
        state.complete(read, Ok(value));
    }
    state
}

fn show(id: u64, host: NativeHost, cx: &mut TestAppContext) {
    let window = cx.add_window(|window, cx| {
        let viewer = Viewer::new(
            id,
            state(),
            cx.focus_handle(),
            cx.focus_handle().tab_stop(true),
            cx.focus_handle().tab_stop(true),
            host,
        );
        viewer.install_focus(window, cx);
        viewer
    });
    cx.update(|cx| cx.default_global::<Shown>().0.push((id, window)));
    cx.run_until_parked();
    // A draw of the window with the handle known.
    window
        .update(cx, |_, _, cx| cx.notify())
        .expect("an open window");
    cx.run_until_parked();
}

#[gpui::test]
fn a_viewer_can_ask_for_a_picture_while_it_draws(cx: &mut TestAppContext) {
    let host = NativeHost {
        load_avatar: load,
        load_image,
        ..drawn_host()
    };
    cx.update(|cx| {
        platform::install_shell(&Shell);
        platform::keep(cx);
        gh_design_system::set_icon_source(&Octicons);
        cx.set_global(Shown::default());
        cx.set_global(commands(host));
    });
    // The first viewer finds an empty cache, the second a cached picture.
    for id in [1, 2] {
        show(id, host, cx);
        let shown = cx.update(|cx| {
            cx.global::<Shown>().0[id as usize - 1]
                .1
                .read(cx)
                .expect("an open window")
                .shows_picture(FACE)
        });
        assert!(shown, "viewer {id}");
    }
    // A row asks for the picture of a body while it draws.
    cx.update(|_| load_image(1, "https://camo.githubusercontent.com/a"));
    cx.run_until_parked();
}
