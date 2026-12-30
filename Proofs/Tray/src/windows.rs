//! The window that the tray icon shows and hides on Windows.

use crate::{
    REOPEN_GUARD, TITLE,
    win32::{self, Event},
};
use gpui::{
    App, AsyncApp, Bounds, Context, FocusHandle, KeyDownEvent, QuitMode, Render, Subscription,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::Win32::Foundation::HWND;

#[derive(Default)]
struct State {
    handle: Option<WindowHandle<Dashboard>>,
    native: Option<HWND>,
    visible: bool,
    /// The view asks the loop to hide the window: Win32 calls must not run inside GPUI's update.
    hide: Option<&'static str>,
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
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, _| {
                println!("key {}", event.keystroke.key);
                if event.keystroke.key == "escape" {
                    view.state.borrow_mut().hide = Some("escape");
                }
            }))
            .size_full()
            .p(px(16.))
            .bg(rgb(0xF7F7F8))
            .text_color(rgb(0x202026))
            .child(TITLE)
    }
}

/// Opens the window hidden. `show` places it before the first frame on screen.
async fn open(state: &Shared, cx: &mut AsyncApp) -> gpui::Result<()> {
    let view_state = state.clone();
    let opening = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(380.), px(480.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                appears_transparent: true,
                ..Default::default()
            }),
            kind: WindowKind::PopUp,
            show: false,
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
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
                    } else if view.was_active {
                        view.was_active = false;
                        view.state.borrow_mut().hide = Some("deactivated");
                    }
                });
                Dashboard {
                    focus,
                    was_active: false,
                    state: view_state,
                    _activation: activation,
                }
            })
        })
    });
    let handle = opening.await?;
    let native = win32::find_window(TITLE);
    if let Some(native) = native {
        win32::resize(native, 380, 480);
    }
    let mut state = state.borrow_mut();
    state.handle = Some(handle);
    state.native = native;
    Ok(())
}

async fn show(state: &Shared, tray: HWND, anchor: Option<(i32, i32)>, cx: &mut AsyncApp) {
    let missing = state.borrow().handle.is_none();
    if missing && let Err(error) = open(state, cx).await {
        eprintln!("the window did not open: {error:#}");
        std::process::exit(1);
    }
    let Some(native) = state.borrow().native else {
        eprintln!("the window has no handle");
        std::process::exit(1);
    };
    if let Some(anchor) = anchor {
        win32::place(native, tray, anchor);
    }
    win32::show(native);
    state.borrow_mut().visible = true;
    println!("shown");
    win32::report_position(native);
}

fn hide(state: &Shared, reason: &str) {
    let (native, visible) = {
        let state = state.borrow();
        (state.native, state.visible)
    };
    if let (Some(native), true) = (native, visible) {
        state.borrow_mut().visible = false;
        if reason == "deactivated" {
            state.borrow_mut().deactivated = Some(Instant::now());
        }
        win32::hide(native);
        println!("hidden reason={reason}");
    }
}

async fn handle(state: &Shared, tray: HWND, event: Event, cx: &mut AsyncApp) {
    match event {
        Event::Show => show(state, tray, None, cx).await,
        Event::Click(x, y) => {
            let recent = state
                .borrow()
                .deactivated
                .is_some_and(|at| at.elapsed() < REOPEN_GUARD);
            if state.borrow().visible {
                hide(state, "toggle");
            } else if recent {
                println!("toggle ignored after deactivation");
            } else {
                show(state, tray, Some((x, y)), cx).await;
            }
        }
    }
}

pub fn run() {
    if !win32::claim_instance() {
        println!("another instance is running");
        return;
    }
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            println!("per-monitor-v2 {}", win32::per_monitor_v2());
            let (sender, events) = mpsc::channel();
            let tray = match win32::install(sender) {
                Ok(tray) => tray,
                Err(error) => {
                    eprintln!("no tray window: {error}");
                    std::process::exit(1);
                }
            };
            let state = Shared::default();
            let closing = state.clone();
            cx.on_window_closed(move |_, id| {
                let mut state = closing.borrow_mut();
                if state.handle.is_some_and(|handle| handle.window_id() == id) {
                    *state = State::default();
                    println!("closed reason=user");
                }
            })
            .detach();
            cx.spawn(async move |cx| {
                let started = Instant::now();
                while started.elapsed() < crate::LIFETIME {
                    // ponytail: polls the channel. The feature should await an async channel.
                    let reason = state.borrow_mut().hide.take();
                    if let Some(reason) = reason {
                        hide(&state, reason);
                    }
                    while let Ok(event) = events.try_recv() {
                        handle(&state, tray, event, cx).await;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
                win32::remove_icon(tray);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
