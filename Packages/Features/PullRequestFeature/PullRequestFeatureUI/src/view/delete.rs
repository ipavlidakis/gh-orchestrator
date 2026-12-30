//! Asks before a comment is deleted. The question is drawn here, because the prompt
//! of GPUI on Linux takes no keys.

use super::composer::{SHEET, SheetCancel, dialog, step};
use super::*;
use crate::commands::delete_comment;
use gh_design_system::{ButtonStyle, button, column, typography};

pub(super) struct DeleteQuestion {
    comment: String,
    /// None until the question has drawn once.
    focus: Option<FocusHandle>,
    previous: Option<FocusHandle>,
}

impl Viewer {
    pub(super) fn ask_to_delete(&mut self, comment: String) {
        self.delete_question = Some(DeleteQuestion {
            comment,
            focus: None,
            previous: None,
        });
    }

    /// Gives a new question the keys.
    pub(super) fn sync_delete_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.delete_question.as_mut();
        let Some(question) = question.filter(|one| one.focus.is_none()) else {
            return;
        };
        let focus = cx.focus_handle();
        question.focus = Some(focus.clone());
        question.previous = window.focused(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }

    fn answer_delete(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.delete_question.take() else {
            return;
        };
        if let Some(previous) = question.previous {
            window.focus(&previous, cx);
        }
        if delete {
            let (id, comment) = (self.id, question.comment);
            cx.defer(move |cx| delete_comment(id, &comment, cx));
        }
        cx.notify();
    }

    pub(super) fn delete_overlay(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let focus = self.delete_question.as_ref()?.focus.clone()?;
        let title = "Delete this comment?";
        let detail = "This deletes the comment from GitHub permanently. You can’t undo it.";
        let viewer = cx.entity().downgrade();
        let answer = move |delete: bool| {
            let viewer = viewer.clone();
            move |window: &mut Window, cx: &mut App| {
                viewer
                    .update(cx, |viewer, cx| viewer.answer_delete(delete, window, cx))
                    .ok();
            }
        };
        let actions = gh_design_system::row()
            .justify_end()
            .gap_2()
            .child(button(
                "viewer-delete-cancel",
                "Cancel",
                ButtonStyle::Regular,
                true,
                p,
                answer(false),
            ))
            .child(button(
                "viewer-delete-confirm",
                "Delete",
                ButtonStyle::Primary,
                !self.state.ended,
                p,
                answer(true),
            ));
        let card = column()
            .id("viewer-delete-card")
            .role(Role::AlertDialog)
            .aria_label(format!("{title} {detail}"))
            .key_context(SHEET)
            .track_focus(&focus)
            // Escape keeps the comment. No key deletes it without a button.
            .on_action({
                let cancel = answer(false);
                move |_: &SheetCancel, window, cx| cancel(window, cx)
            })
            .capture_action({
                let focus = focus.clone();
                move |_: &Tab, window, cx| step(&focus, false, window, cx)
            })
            .capture_action(move |_: &BackTab, window, cx| step(&focus, true, window, cx))
            .child(div().text_size(px(typography::PAGE_TITLE)).child(title))
            .child(div().text_color(p.secondary).child(detail))
            .child(actions);
        Some(dialog("viewer-delete-question", card, 420., p))
    }
}
