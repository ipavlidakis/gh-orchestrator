mod platform;
mod viewer;

use gpui::{
    AccessibleAction, App, Bounds, Context, Div, FocusHandle, FontWeight, Global, KeyBinding,
    Render, Rgba, Role, Stateful, TitlebarOptions, Toggled, Window, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, actions, div, prelude::*, px, rgb, size,
};
use platform::Event;
use viewer::Viewer;

actions!(proof, [Tab, BackTab, Cancel]);

struct Shell {
    dashboard: WindowHandle<Dashboard>,
    settings: Option<WindowHandle<Settings>>,
    viewer: Option<WindowHandle<Viewer>>,
    saved_dock: bool,
    smoke: bool,
}
impl Global for Shell {}

pub fn main() {
    gpui_platform::application().run(|cx| {
        platform::install(cx);
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("shift-tab", BackTab, None),
            KeyBinding::new("escape", Cancel, None),
        ]);
        let mut options = window_options(None, 440., 152., cx);
        options.kind = WindowKind::PopUp;
        options.is_movable = false;
        options.is_resizable = false;
        options.is_minimizable = false;
        options.window_background = WindowBackgroundAppearance::Blurred;
        let open = cx.open_window(options, |window, cx| {
            platform::watch(window, platform::DASHBOARD);
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Dashboard { more: false, focus }
            })
        });
        cx.spawn(async move |cx| {
            let dashboard = open.await.expect("open GPUI dashboard");
            cx.update(|cx| {
                let smoke = std::env::args().any(|arg| arg == "--metal-smoke");
                cx.set_global(Shell {
                    dashboard,
                    settings: None,
                    viewer: None,
                    saved_dock: false,
                    smoke,
                });
                platform::log(c"dashboard-prewarmed");
                if smoke {
                    dashboard
                        .update(cx, |_, window, _| {
                            platform::show_dashboard(window);
                            window.on_next_frame(|window, cx| {
                                platform::report_metal(window, platform::DASHBOARD);
                                cx.defer(|cx| show_viewer(true, cx));
                            });
                        })
                        .ok();
                }
            });
        })
        .detach();
    });
}

fn window_options(title: Option<&'static str>, width: f32, height: f32, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: title.map(|title| TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        show: false,
        focus: false,
        ..Default::default()
    }
}

fn dismiss_dashboard(cx: &mut App) {
    let dashboard = cx.global::<Shell>().dashboard;
    dashboard
        .update(cx, |_, window, _| platform::hide_dashboard(window))
        .ok();
}

fn show_settings(cx: &mut App) {
    dismiss_dashboard(cx);
    platform::log(c"settings-requested");
    let existing = cx.global::<Shell>().settings;
    if existing.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| platform::show_window(window))
            .is_ok()
    }) {
        return;
    }
    let options = window_options(Some("Toolkit Settings"), 820., 620., cx);
    let open = cx.open_window(options, |window, cx| {
        platform::watch(window, platform::PREFERENCES);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Settings { focus }
        })
    });
    cx.spawn(async move |cx| {
        let handle = open.await.expect("open GPUI Settings");
        cx.update(|cx| {
            cx.global_mut::<Shell>().settings = Some(handle);
            handle
                .update(cx, |_, window, _| platform::show_window(window))
                .ok();
        });
    })
    .detach();
}

fn show_viewer(files: bool, cx: &mut App) {
    dismiss_dashboard(cx);
    platform::log(c"viewer-requested");
    let existing = cx.global::<Shell>().viewer;
    if existing.is_some_and(|handle| {
        handle
            .update(cx, |viewer, window, cx| {
                platform::show_window(window);
                viewer.select(files, window, cx);
            })
            .is_ok()
    }) {
        return;
    }
    let options = window_options(Some("Toolkit pull request"), 960., 640., cx);
    let open = cx.open_window(options, move |window, cx| {
        platform::watch(window, platform::VIEWER);
        window.on_window_should_close(cx, |window, cx| {
            if let Some(viewer) = window.root::<Viewer>().flatten() {
                viewer.update(cx, |viewer, _| viewer.close());
            }
            true
        });
        cx.new(|cx| Viewer::new(files, window, cx))
    });
    cx.spawn(async move |cx| {
        let handle = open.await.expect("open GPUI viewer");
        cx.update(|cx| {
            cx.global_mut::<Shell>().viewer = Some(handle);
            handle
                .update(cx, |_, window, _| {
                    platform::show_window(window);
                    window.on_next_frame(|window, _| {
                        platform::report_metal(window, platform::VIEWER)
                    });
                })
                .ok();
        });
    })
    .detach();
}

fn quit(cx: &mut App) {
    platform::remove();
    cx.quit();
}

fn handle(event: Event, cx: &mut App) {
    if !cx.has_global::<Shell>() {
        return;
    }
    let dashboard = cx.global::<Shell>().dashboard;
    match event.action {
        platform::STATUS | platform::DRIVE_OPEN => {
            dashboard
                .update(cx, |_, window, _| {
                    if event.action == platform::STATUS && platform::visible(window) {
                        platform::hide_dashboard(window);
                    } else {
                        platform::show_dashboard(window);
                    }
                })
                .ok();
        }
        platform::DISMISS => dismiss_dashboard(cx),
        platform::SETTINGS => show_settings(cx),
        platform::APPEARANCE => cx.refresh_windows(),
        platform::DRIVE_FILES => show_viewer(true, cx),
        platform::DRIVE_CONVERSATION => show_viewer(false, cx),
        platform::DRIVE_QUIT => quit(cx),
        platform::DRIVE_CAPTURE => {
            capture_shell(cx);
            let viewer = cx.global::<Shell>().viewer;
            if let Some(viewer) = viewer {
                viewer
                    .update(cx, |viewer, window, cx| viewer.event(event, window, cx))
                    .ok();
            }
        }

        _ => {
            let viewer = cx.global::<Shell>().viewer;
            let handled = viewer.is_some_and(|viewer| {
                viewer
                    .update(cx, |viewer, window, cx| {
                        viewer.event(event, window, cx);
                    })
                    .is_ok()
            });
            if !handled && event.action == platform::DEFERRED {
                platform::log(c"stale-document-completion-rejected");
            }
        }
    }
}

fn capture_shell(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let (dashboard, settings) = (shell.dashboard, shell.settings);
    dashboard
        .update(cx, |_, window, _| {
            capture_frame(window, "gpui-dashboard.png")
        })
        .ok();
    if let Some(settings) = settings {
        settings
            .update(cx, |_, window, _| {
                capture_frame(window, "gpui-settings.png")
            })
            .ok();
    }
}

fn capture_frame(window: &Window, name: &'static str) {
    #[cfg(feature = "visual-readback")]
    if let Some(folder) = std::env::var_os("GHO_PROOF_SHOTS") {
        if platform::visible(window) {
            let path = std::path::Path::new(&folder).join(name);
            match window.render_to_image() {
                Ok(image) => match image.save(path) {
                    Ok(()) => eprintln!(
                        "gpui-frame-captured {name} {}x{}",
                        image.width(),
                        image.height()
                    ),
                    Err(error) => eprintln!("gpui-frame-write-failed {name}: {error}"),
                },
                Err(error) => eprintln!("gpui-frame-readback-failed {name}: {error}"),
            }
        }
    }
    #[cfg(not(feature = "visual-readback"))]
    let _ = (window, name);
}

#[derive(Clone, Copy)]
struct Palette {
    background: Rgba,
    foreground: Rgba,
    secondary: Rgba,
    border: Rgba,
    flat: bool,
}
impl Palette {
    fn current() -> Self {
        let (dark, flat) = platform::appearance();
        let flat = flat || std::env::var("GHO_PROOF_FLAT").is_ok_and(|value| value == "1");
        if dark {
            Self {
                background: rgb(0x232326),
                foreground: rgb(0xeeeeef),
                secondary: rgb(0xb4b3b8),
                border: rgb(0x595860),
                flat,
            }
        } else {
            Self {
                background: rgb(0xf7f7f8),
                foreground: rgb(0x202026),
                secondary: rgb(0x5c5c63),
                border: rgb(0xc8c7cd),
                flat,
            }
        }
    }
}

fn surface(palette: Palette) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .p(px(14.))
        .text_size(px(12.5))
        .text_color(palette.foreground)
        .bg(palette.background)
}

fn row() -> Div {
    div().flex().items_center().gap_2().flex_none()
}

fn control(
    id: &'static str,
    label: &'static str,
    palette: Palette,
    role: Role,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let on_click = action.clone();
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .role(role)
        .aria_label(label)
        .flex()
        .items_center()
        .text_size(px(12.5))
        .min_h(px(28.))
        .px_2()
        .rounded(px(7.))
        .border_1()
        .border_color(palette.border)
        .focus(|style| style.border_color(rgb(0x6a60ae)))
        .cursor_pointer()
        .on_click(move |_, window, cx| on_click(window, cx))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            action(window, cx)
        })
        .child(label)
}

fn keyboard<T: 'static>(root: Div, focus: &FocusHandle, cx: &Context<T>) -> Stateful<Div> {
    root.id("root")
        .track_focus(focus)
        .on_action(cx.listener(|_, _: &Tab, window, cx| window.focus_next(cx)))
        .on_action(cx.listener(|_, _: &BackTab, window, cx| window.focus_prev(cx)))
}

struct Dashboard {
    more: bool,
    focus: FocusHandle,
}

impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current();
        let more = cx.entity().downgrade();
        let backplate = if palette.flat {
            palette.background
        } else {
            palette.background.opacity(0.96)
        };
        let root = surface(palette).rounded(px(12.)).bg(backplate);
        keyboard(root, &self.focus, cx)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Needs my review"),
                    )
                    .child(control(
                        "more",
                        "More",
                        palette,
                        Role::Button,
                        move |_, cx| {
                            more.update(cx, |dashboard, cx| {
                                dashboard.more = !dashboard.more;
                                cx.notify();
                            })
                            .ok();
                        },
                    )),
            )
            .child(
                row()
                    .child(control(
                        "pr",
                        "Add a fixture line",
                        palette,
                        Role::Button,
                        |_, cx| {
                            cx.defer(|cx| show_viewer(false, cx));
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(palette.secondary)
                            .child("fixture/project #1 · Ready"),
                    ),
            )
            .when(self.more, |root| {
                root.child(
                    row()
                        .child(control(
                            "settings",
                            "Settings…",
                            palette,
                            Role::Button,
                            |_, cx| cx.defer(show_settings),
                        ))
                        .child(control("quit", "Quit", palette, Role::Button, |_, cx| {
                            cx.defer(quit)
                        })),
                )
            })
    }
}

struct Settings {
    focus: FocusHandle,
}
impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current();
        let saved = cx.global::<Shell>().saved_dock;
        keyboard(surface(palette), &self.focus, cx)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("General"),
            )
            .child(
                row()
                    .child(
                        control(
                            "dock",
                            "Show Dock icon",
                            palette,
                            Role::CheckBox,
                            |_, cx| {
                                let shell = cx.global_mut::<Shell>();
                                shell.saved_dock = !shell.saved_dock;
                                platform::sync_dock(shell.saved_dock);
                                cx.refresh_windows();
                            },
                        )
                        .aria_toggled(if saved {
                            Toggled::True
                        } else {
                            Toggled::False
                        }),
                    )
                    .child(if saved { "On" } else { "Off" }),
            )
            .child(
                div()
                    .text_color(palette.secondary)
                    .child("Closing the last window restores this setting."),
            )
    }
}
