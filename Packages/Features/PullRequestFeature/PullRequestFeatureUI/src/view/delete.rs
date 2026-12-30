//! Asks before a comment is deleted, and before a change that ends work on the pull
//! request where the app draws the question, because the prompt of GPUI on Linux takes no
//! keys. A system with an alert asks about a comment with it.

use super::question::Card;
use super::*;
use crate::commands::{change_lifecycle, commands, delete_comment};
use crate::review::LifecycleChange;
use gh_design_system::{ButtonStyle, button};
use gpui::{PromptButton, PromptLevel};

const TITLE: &str = "Delete this comment?";
const DETAIL: &str = "This deletes the comment from GitHub permanently. You can’t undo it.";

/// Asks first, and deletes the comment after a yes.
pub(super) fn request(id: u64, comment: String, cx: &mut App) {
    if commands(cx).native_host.drawn {
        update(id, cx, move |view| view.ask(Asked::Delete(comment)));
        return;
    }
    let Some(answer) = crate::commands::handle(id, cx).and_then(|handle| {
        let buttons = [PromptButton::ok("Delete"), PromptButton::cancel("Cancel")];
        handle
            .update(cx, |_, window, cx| {
                window.prompt(PromptLevel::Warning, TITLE, Some(DETAIL), &buttons, cx)
            })
            .ok()
    }) else {
        return;
    };
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| delete_comment(id, &comment, cx));
        }
    })
    .detach();
}

#[derive(Clone)]
pub(super) enum Asked {
    Delete(String),
    Lifecycle(LifecycleChange),
}

pub(super) struct DeleteQuestion {
    asked: Asked,
    /// None until the question has drawn once.
    focus: Option<FocusHandle>,
    previous: Option<FocusHandle>,
}

impl Viewer {
    pub(super) fn ask(&mut self, asked: Asked) {
        self.delete_question = Some(DeleteQuestion {
            asked,
            focus: None,
            previous: None,
        });
    }

    /// Gives a new question the keys.
    pub(super) fn sync_delete_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A change that the pull request no longer allows is not asked about.
        let gone = self.delete_question.as_ref().is_some_and(|question| {
            matches!(&question.asked, Asked::Lifecycle(change)
                if !self.state.lifecycle_changes().contains(change))
        });
        if gone && let Some(previous) = self.delete_question.take().and_then(|one| one.previous) {
            window.defer(cx, move |window, cx| window.focus(&previous, cx));
        }
        let question = self.delete_question.as_mut();
        let Some(question) = question.filter(|one| one.focus.is_none()) else {
            return;
        };
        let focus = cx.focus_handle();
        question.focus = Some(focus.clone());
        question.previous = window.focused(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }

    fn answer_delete(&mut self, confirmed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(question) = self.delete_question.take() else {
            return;
        };
        if let Some(previous) = question.previous {
            window.focus(&previous, cx);
        }
        if confirmed {
            let id = self.id;
            match question.asked {
                Asked::Delete(comment) => cx.defer(move |cx| delete_comment(id, &comment, cx)),
                Asked::Lifecycle(change) => cx.defer(move |cx| change_lifecycle(id, change, cx)),
            }
        }
        cx.notify();
    }

    pub(super) fn delete_overlay(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let question = self.delete_question.as_ref()?;
        let focus = question.focus.clone()?;
        let (title, detail, confirm) = match &question.asked {
            Asked::Delete(_) => (TITLE, DETAIL, "Delete"),
            Asked::Lifecycle(change) => {
                let (title, detail) = change.confirmation()?;
                (title, detail, change.title())
            }
        };
        let viewer = cx.entity().downgrade();
        let answer = move |delete: bool| {
            let viewer = viewer.clone();
            move |window: &mut Window, cx: &mut App| {
                viewer
                    .update(cx, |viewer, cx| viewer.answer_delete(delete, window, cx))
                    .ok();
            }
        };
        let yes = button(
            "viewer-delete-confirm",
            confirm,
            ButtonStyle::Primary,
            !self.state.ended,
            p,
            answer(true),
        );
        let card = Card {
            ids: ["viewer-delete-question", "viewer-delete-card"],
            title,
            detail,
            focus: &focus,
            cancel: ["viewer-delete-cancel", "Cancel"],
            no: answer(false),
            body: None,
            aside: None,
            yes: yes.into_any_element(),
        };
        Some(card.show(p))
    }
}

#[cfg(test)]
mod tests;
