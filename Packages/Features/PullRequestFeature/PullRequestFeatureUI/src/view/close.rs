//! Asks before a comment that was not sent goes away with its window or with the app.
//! Only the drawn viewer needs it: its drafts live only as long as the window. The
//! question is drawn here, because the prompt of GPUI on Linux takes no keys.

use super::composer::{SHEET, SheetCancel, dialog, step};
use super::*;
use gh_design_system::{ButtonStyle, Press, button, column, typography};
use gpui::{AnyWindowHandle, ClipboardItem, WindowHandle};

pub(super) struct Question {
    /// The answer yes quits the app, and does not only close the window.
    quit: bool,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
    /// The drafts that go away with the answer yes.
    texts: Vec<String>,
    /// GitHub did not say whether it received one of them.
    uncertain: bool,
    /// Another change that GitHub has yet to confirm.
    other: Option<&'static str>,
}

/// What a window loses when it goes away.
#[derive(Default)]
struct Loses {
    texts: Vec<String>,
    uncertain: bool,
    other: Option<&'static str>,
}

impl Viewer {
    /// Ends the session of the window. True means that it holds a draft and stays open.
    pub fn end_session(&mut self, cx: &mut Context<Self>) -> bool {
        let keeps = !self.drafting(cx).texts.is_empty();
        if keeps {
            self.state.end_session();
            cx.notify();
        }
        keeps
    }

    /// The text of the window that was not sent.
    fn drafting(&mut self, cx: &App) -> Loses {
        self.flush_sheet(cx);
        let writes = &self.state.writes;
        let texts: Vec<_> = writes.drafts().into_iter().map(str::to_owned).collect();
        // GitHub can have a change that is on its way.
        let pending = writes.phase().is_some();
        let other = writes.unconfirmed_change().filter(|_| !texts.is_empty());
        Loses {
            uncertain: pending && other.is_none() && !texts.is_empty(),
            other,
            texts,
        }
    }

    fn ask_to_discard(
        &mut self,
        quit: bool,
        loses: Loses,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = match self.question.take() {
            Some(question) => question.previous,
            None => window.focused(cx),
        };
        let focus = cx.focus_handle();
        let target = focus.clone();
        window.defer(cx, move |window, cx| window.focus(&target, cx));
        // One question at a time.
        if let Some(sheet) = &mut self.sheet {
            sheet.discarding = false;
        }
        self.question = Some(Question {
            quit,
            focus,
            previous,
            texts: loses.texts,
            uncertain: loses.uncertain,
            other: loses.other,
        });
        cx.notify();
    }

    fn keep_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.question.take().and_then(|question| question.previous) {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn question_overlay(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let question = self.question.as_ref()?;
        let (quit, focus) = (question.quit, question.focus.clone());
        let count = question.texts.len();
        let drafts = match count {
            1 => "your comment draft".to_owned(),
            count => format!("{count} comment drafts"),
        };
        let title = match quit {
            true => format!("Quit and discard {drafts}?"),
            false => format!("Discard {drafts}?"),
        };
        let detail = match (question.uncertain, count) {
            (true, _) => "GitHub may not have received your comment.",
            (false, 1) => "The comment that you wrote was not sent.",
            (false, _) => "The comments that you wrote were not sent.",
        };
        let detail = match question.other {
            Some(other) => format!("{detail} {other}"),
            None => detail.to_owned(),
        };
        // The person may not be able to open a draft again, so its text is here to copy.
        let copied = question.texts.join("\n\n");
        let texts = column()
            .id("viewer-discard-texts")
            .role(Role::Label)
            .aria_label(copied.clone())
            .max_h(px(160.))
            .overflow_y_scroll()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(p.border)
            .children(question.texts.iter().map(|text| div().child(text.clone())));
        let viewer = cx.entity().downgrade();
        let keep = move |window: &mut Window, cx: &mut App| {
            viewer
                .update(cx, |viewer, cx| viewer.keep_editing(window, cx))
                .ok();
        };
        let actions = gh_design_system::row()
            .justify_end()
            .gap_2()
            .child(button(
                "viewer-discard-copy",
                "Copy text",
                ButtonStyle::Regular,
                true,
                p,
                move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())),
            ))
            .child(div().flex_1())
            .child(button(
                "viewer-discard-keep",
                "Keep editing",
                ButtonStyle::Regular,
                true,
                p,
                keep.clone(),
            ))
            .child(button(
                "viewer-discard",
                if quit { "Quit" } else { "Discard" },
                ButtonStyle::Primary,
                true,
                p,
                move |window, cx| {
                    if quit {
                        cx.quit();
                    } else {
                        window.remove_window();
                    }
                },
            ));
        let card = column()
            .id("viewer-discard-card")
            .role(Role::AlertDialog)
            .aria_label(format!("{title} {detail}"))
            .key_context(SHEET)
            .track_focus(&focus)
            // Escape and Return on the card keep the draft.
            .on_action({
                let keep = keep.clone();
                move |_: &SheetCancel, window, cx| keep(window, cx)
            })
            .on_action(move |_: &Press, window, cx| keep(window, cx))
            .capture_action({
                let focus = focus.clone();
                move |_: &Tab, window, cx| step(&focus, false, window, cx)
            })
            .capture_action(move |_: &BackTab, window, cx| step(&focus, true, window, cx))
            .child(div().text_size(px(typography::PAGE_TITLE)).child(title))
            .child(div().text_color(p.secondary).child(detail))
            .child(texts)
            .child(actions);
        Some(dialog("viewer-discard-question", card, 420., p))
    }
}

/// The line that says why a window that outlived its session changes nothing.
pub(super) fn ended_status(p: Palette) -> Div {
    gh_design_system::row().child(gh_design_system::alert_line(
        "viewer-status-ended",
        crate::state::ENDED,
        typography::METADATA,
        p.danger,
    ))
}

/// The close button and keys of the system.
pub fn guard_window(window: &mut Window, cx: &mut App) {
    window.on_window_should_close(cx, |window, cx| !holds_back(window, cx));
}

/// Closes a window of the app, after a yes if it holds a draft.
pub fn close_window(handle: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        handle
            .update(cx, |_, window, cx| {
                if !holds_back(window, cx) {
                    window.remove_window();
                }
            })
            .ok();
    });
}

/// Quits with `quit`, after a yes if one of these windows holds a draft. It runs after the
/// current update: a key or a menu calls this while a window updates, and that window
/// cannot be read then.
pub fn quit_unless_drafting(windows: Vec<WindowHandle<Viewer>>, quit: fn(&App), cx: &mut App) {
    cx.defer(move |cx| {
        // One question names the drafts of every window.
        let (mut holder, mut all) = (None, Loses::default());
        for handle in windows {
            let Ok(loses) = handle.update(cx, |viewer, _, cx| viewer.drafting(cx)) else {
                // An open window that cannot be read can hold a draft: stay.
                if cx.windows().contains(&handle.into()) {
                    return;
                }
                continue;
            };
            if !loses.texts.is_empty() {
                holder.get_or_insert(handle);
            }
            all.texts.extend(loses.texts);
            all.uncertain |= loses.uncertain;
            all.other = all.other.or(loses.other);
        }
        let Some(holder) = holder else {
            return quit(cx);
        };
        holder
            .update(cx, |viewer, window, cx| {
                window.activate_window();
                viewer.ask_to_discard(true, all, window, cx);
            })
            .ok();
    });
}

/// Asks, if the window holds a draft. True means that it must stay open.
fn holds_back(window: &mut Window, cx: &mut App) -> bool {
    let Some(viewer) = window.root::<Viewer>().flatten() else {
        return false;
    };
    viewer.update(cx, |viewer, cx| {
        let loses = viewer.drafting(cx);
        let drafting = !loses.texts.is_empty();
        if drafting {
            viewer.ask_to_discard(false, loses, window, cx);
        }
        drafting
    })
}

#[cfg(test)]
mod tests;
