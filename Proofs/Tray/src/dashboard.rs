//! The window that the tray icon toggles, in the form that the desktop supports.

use crate::{
    REOPEN_GUARD, TITLE,
    bus::{self, Event},
};
use gpui::{
    AnyWindowHandle, App, Bounds, Context, FocusHandle, KeyDownEvent, Pixels, QuitMode, Render,
    Subscription, TitlebarOptions, Window, WindowBounds, WindowDecorations, WindowKind,
    WindowOptions, div, point, prelude::*, px, rgb, size,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};

const APP_ID: &str = "gho-tray-proof";
const WIDTH: f32 = 380.;
const HEIGHT: f32 = 480.;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Form {
    /// Wayland with layer-shell.
    Layer,
    /// X11, placed near the click.
    Placed,
    /// A compositor-positioned window.
    Normal,
}

#[derive(Default)]
struct State {
    window: Option<AnyWindowHandle>,
    host: Option<bool>,
    deactivated: Option<Instant>,
}

type Shared = Rc<RefCell<State>>;

struct Dashboard {
    focus: FocusHandle,
    was_active: bool,
    state: Shared,
    _activation: Subscription,
}

impl Render for Dashboard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, _| {
                println!("key {}", event.keystroke.key);
                if event.keystroke.key == "escape" {
                    close(&view.state, window, "escape");
                }
            }))
            .size_full()
            .p(px(16.))
            .bg(rgb(0xF7F7F8))
            .text_color(rgb(0x202026))
            .child(TITLE)
    }
}

fn close(state: &Shared, window: &mut Window, reason: &str) {
    state.borrow_mut().window = None;
    window.remove_window();
    println!("closed reason={reason}");
}

fn form(cx: &App) -> Form {
    match std::env::var("GHO_TRAY_FORM").as_deref() {
        Ok("layer") => return Form::Layer,
        Ok("x11") => return Form::Placed,
        Ok("normal") => return Form::Normal,
        _ => {}
    }
    #[cfg(target_os = "linux")]
    match cx.compositor_name() {
        "X11" => return Form::Placed,
        "Wayland" => return Form::Layer,
        _ => {}
    }
    let _ = cx;
    Form::Normal
}

/// Without a tray the window needs a title bar and a close button. A layer-shell
/// surface has neither.
fn form_now(state: &Shared, cx: &App) -> Form {
    if state.borrow().host == Some(true) {
        form(cx)
    } else {
        Form::Normal
    }
}

/// Under the click in the upper half of the screen, over it in the lower half, and on screen.
/// ponytail: treats the click's pixels as GPUI's logical pixels, which is wrong above scale 1.
fn placed(click: Option<(i32, i32)>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let (width, height) = (f32::from(screen.size.width), f32::from(screen.size.height));
    let (x, y) = click.map_or((width, 0.), |(x, y)| (x as f32, y as f32));
    let left = (x - WIDTH / 2.).clamp(0., (width - WIDTH).max(0.));
    let top = if y < height / 2. {
        y + 8.
    } else {
        y - HEIGHT - 8.
    };
    let top = top.clamp(0., (height - HEIGHT).max(0.));
    Bounds::new(point(px(left), px(top)), size(px(WIDTH), px(HEIGHT)))
}

#[cfg(target_os = "linux")]
fn layer_kind() -> WindowKind {
    use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
    let exclusive = std::env::var("GHO_TRAY_KEYBOARD").as_deref() == Ok("exclusive");
    WindowKind::LayerShell(LayerShellOptions {
        namespace: APP_ID.into(),
        layer: Layer::Top,
        anchor: Anchor::TOP | Anchor::RIGHT,
        margin: Some((px(8.), px(8.), px(0.), px(0.))),
        keyboard_interactivity: if exclusive {
            KeyboardInteractivity::Exclusive
        } else {
            KeyboardInteractivity::OnDemand
        },
        ..Default::default()
    })
}

#[cfg(not(target_os = "linux"))]
fn layer_kind() -> WindowKind {
    WindowKind::Normal
}

fn options(form: Form, click: Option<(i32, i32)>, cx: &App) -> WindowOptions {
    let screen = cx.primary_display().map_or_else(
        || Bounds::new(point(px(0.), px(0.)), size(px(1024.), px(768.))),
        |display| display.bounds(),
    );
    let bounds = match form {
        Form::Placed => placed(click, screen),
        _ => Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            ..Default::default()
        }),
        kind: match form {
            Form::Layer => layer_kind(),
            // An override-redirect window: placed exactly, but no window manager gives it focus.
            Form::Placed if std::env::var_os("GHO_TRAY_X11_POPUP").is_some() => WindowKind::PopUp,
            _ => WindowKind::Normal,
        },
        window_decorations: Some(if form == Form::Placed {
            WindowDecorations::Client
        } else {
            WindowDecorations::Server
        }),
        app_id: Some(APP_ID.into()),
        ..Default::default()
    }
}

fn open_as(state: &Shared, form: Form, click: Option<(i32, i32)>, cx: &mut App) {
    let options = options(form, click, cx);
    let view_state = state.clone();
    let opening = cx.open_window(options, move |window, cx| {
        window.on_next_frame(|window, _| {
            window.on_next_frame(|_, _| println!("drawn"));
        });
        cx.new(|cx: &mut Context<Dashboard>| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let activation = cx.observe_window_activation(window, |view, window, _| {
                let active = window.is_window_active();
                println!("active {active}");
                if active {
                    view.was_active = true;
                } else if view.was_active && view.state.borrow().host == Some(true) {
                    view.state.borrow_mut().deactivated = Some(Instant::now());
                    close(&view.state, window, "deactivated");
                }
            });
            Dashboard {
                focus,
                was_active: false,
                state: view_state,
                _activation: activation,
            }
        })
    });
    let state = state.clone();
    cx.spawn(async move |cx| match opening.await {
        Ok(handle) => {
            println!("opened form={form:?}");
            state.borrow_mut().window = Some(handle.into());
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            });
        }
        // GNOME has no layer-shell, and GPUI reports that as an error here.
        Err(error) if form == Form::Layer => {
            println!("layer-shell unavailable: {error:#}");
            cx.update(|cx| open_as(&state, Form::Normal, click, cx));
        }
        Err(error) => {
            eprintln!("the window did not open: {error:#}");
            std::process::exit(1);
        }
    })
    .detach();
}

fn handle(state: &Shared, event: Event, cx: &mut App) {
    let open = state.borrow().window;
    match event {
        Event::Host(present) => {
            let first = state.borrow_mut().host.replace(present).is_none();
            // Without a tray the window is the only way in.
            if !present && first && open.is_none() {
                open_as(state, form_now(state, cx), None, cx);
            }
        }
        Event::Show => match open {
            Some(window) => {
                println!("shown");
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
            None => open_as(state, form_now(state, cx), None, cx),
        },
        Event::Toggle(click) => match open {
            Some(window) => {
                let _ = window.update(cx, |_, window, _| close(state, window, "toggle"));
            }
            None => {
                let recent = state
                    .borrow()
                    .deactivated
                    .is_some_and(|at| at.elapsed() < REOPEN_GUARD);
                if recent {
                    println!("toggle ignored after deactivation");
                } else {
                    open_as(state, form_now(state, cx), click, cx);
                }
            }
        },
    }
}

pub fn run() {
    let (sender, events) = mpsc::channel();
    match bus::start(sender) {
        Ok(true) => {}
        Ok(false) => {
            println!("another instance is running");
            return;
        }
        Err(error) => {
            eprintln!("no session bus: {error}");
            std::process::exit(1);
        }
    }
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let state = Shared::default();
            let closing = state.clone();
            // Only a close that the app did not start still has its window in the state.
            cx.on_window_closed(move |cx, id| {
                let mut state = closing.borrow_mut();
                if state.window.is_some_and(|window| window.window_id() == id) {
                    state.window = None;
                    println!("closed reason=user");
                    if state.host != Some(true) {
                        cx.quit();
                    }
                }
            })
            .detach();
            cx.spawn(async move |cx| {
                let started = Instant::now();
                while started.elapsed() < crate::LIFETIME {
                    // ponytail: polls the channel. The feature should await an async channel.
                    while let Ok(event) = events.try_recv() {
                        cx.update(|cx| handle(&state, event, cx));
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

/// Takes the focus from the dashboard, as another app would.
pub fn other_window() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(20.), px(200.)),
                    size(px(300.), px(200.)),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Other window".into()),
                    ..Default::default()
                }),
                app_id: Some("gho-tray-other".into()),
                ..Default::default()
            };
            let opening = cx.open_window(options, |_, cx| cx.new(|_| Other));
            cx.spawn(async move |cx| {
                if let Ok(handle) = opening.await {
                    cx.update(|cx| {
                        let _ = handle.update(cx, |_, window, _| window.activate_window());
                    });
                    println!("other window open");
                }
                cx.background_executor().timer(crate::LIFETIME).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}

struct Other;

impl Render for Other {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0xFFFFFF))
    }
}
