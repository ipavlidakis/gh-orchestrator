//! Asks before a comment that was not sent goes away with its window or with the app.
//! Only the drawn viewer needs it: its drafts live only as long as the window.

use crate::Viewer;
use gpui::{AnyWindowHandle, App, PromptButton, PromptLevel, Window, WindowHandle};

/// The close button and keys of the system.
pub fn guard_window(window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    window.on_window_should_close(cx, move |window, cx| {
        if !unsent(window, cx) {
            return true;
        }
        ask_to_discard(handle, window, cx);
        false
    });
}

/// Closes a window of the app, after a yes if it holds a draft.
pub fn close_window(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        handle
            .update(cx, |_, window, cx| {
                if unsent(window, cx) {
                    ask_to_discard(handle, window, cx);
                } else {
                    window.remove_window();
                }
            })
            .ok();
    });
}

/// Quits, after a yes if one of these windows holds a draft. True means that the app
/// quits now.
pub fn quit_unless_drafting(windows: Vec<WindowHandle<Viewer>>, cx: &mut App) -> bool {
    let holder = windows.into_iter().find(|handle| {
        handle
            .read(cx)
            .is_ok_and(|viewer| viewer.state.writes.unsent())
    });
    let Some(holder) = holder else {
        cx.quit();
        return true;
    };
    cx.defer(move |cx| {
        holder
            .update(cx, |_, window, cx| {
                window.activate_window();
                ask(
                    window,
                    "Quit and discard your comment draft?",
                    "Quit",
                    cx,
                    |cx| cx.quit(),
                );
            })
            .ok();
    });
    false
}

fn unsent(window: &Window, cx: &App) -> bool {
    window
        .root::<Viewer>()
        .flatten()
        .is_some_and(|viewer| viewer.read(cx).state.writes.unsent())
}

fn ask_to_discard(handle: AnyWindowHandle, window: &mut Window, cx: &mut App) {
    let close = move |cx: &mut App| {
        handle
            .update(cx, |_, window, _| window.remove_window())
            .ok();
    };
    ask(window, "Discard your comment draft?", "Discard", cx, close);
}

fn ask(
    window: &mut Window,
    question: &str,
    confirm: &'static str,
    cx: &mut App,
    then: impl FnOnce(&mut App) + 'static,
) {
    let answer = window.prompt(
        PromptLevel::Warning,
        question,
        Some("The comment that you wrote was not sent."),
        &[
            PromptButton::ok(confirm),
            PromptButton::cancel("Keep editing"),
        ],
        cx,
    );
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(then);
        }
    })
    .detach();
}

#[cfg(test)]
mod tests;
