//! The dialog that changes the title. It stays open, with the draft, until
//! GitHub confirms the change.

use super::composer::{SHEET, SheetCancel, dialog, step};
use super::*;
use crate::commands::commands;
use crate::review::{Field, Phase};
use gh_design_system::{
    ButtonStyle, TextFieldHandle, TextFieldKind, TextFieldModel, button, column, live_alert,
    spinner, typography,
};
use gpui::SharedString;
use std::{cell::RefCell, rc::Rc};

gpui::actions!(gh_viewer_rename, [RenameSubmit]);

/// The key context of the title field.
pub const RENAME: &str = "ViewerRename";

pub(super) struct Rename {
    /// The field of the system, where it has one, for its spelling check and input methods.
    field: Box<dyn TextFieldHandle>,
    /// What the field holds.
    draft: Rc<RefCell<String>>,
    focus: FocusHandle,
    /// Where the keyboard was before.
    opener: Option<FocusHandle>,
    /// The title that the draft replaces: the one that the viewer last saw here.
    previous: String,
    /// The title changed on GitHub, and the viewer has not saved since.
    moved: bool,
    /// The title that was sent to GitHub.
    sent: Option<String>,
    editable: bool,
}

/// Opens the dialog of the viewer `id`.
pub(super) fn open(id: u64, cx: &mut App) {
    if let Some(handle) = crate::commands::handle(id, cx) {
        handle
            .update(cx, |view, window, cx| view.open_rename(window, cx))
            .ok();
    }
}

fn submit(id: u64, cx: &mut App) {
    // A button and a key run while the window updates, and the change updates it too.
    cx.defer(move |cx| {
        let Some(handle) = crate::commands::handle(id, cx) else {
            return;
        };
        let send = handle.update(cx, |view, window, cx| view.send_title(window, cx));
        if let Ok(Some((title, previous))) = send {
            let rename = commands(cx).rename.clone();
            rename(id, &title, &previous, cx);
        }
    });
}

fn cancel(id: u64, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(handle) = crate::commands::handle(id, cx) {
            handle
                .update(cx, |view, window, cx| view.close_rename(window, cx))
                .ok();
        }
    });
}

impl Viewer {
    pub(super) fn open_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(summary) = &self.state.summary else {
            return;
        };
        let previous = summary.title.clone();
        let model = TextFieldModel {
            kind: TextFieldKind::Text,
            label: "Title".into(),
            placeholder: "Title".into(),
            value: previous.clone(),
        };
        let draft = Rc::new(RefCell::new(previous.clone()));
        let edited = draft.clone();
        let edited = Box::new(move |value: String, _: &mut App| *edited.borrow_mut() = value);
        let mount = commands(cx).mount_text_field;
        let Some(field) = mount(&model, edited, window, cx) else {
            return;
        };
        let opener = window.focused(cx);
        let focus = field.focus_handle();
        window.focus(&focus, cx);
        if let Some(view) = field.native_view() {
            view.reserve_action::<RenameSubmit>();
            view.reserve_action::<SheetCancel>();
            // It joins the window with the next frame, and takes the keyboard of the system then.
            let focus_native = self.host.focus_native;
            window.on_next_frame(move |window, cx| {
                focus_native(window);
                window.focus(&focus, cx);
            });
        }
        self.rename = Some(Rename {
            field,
            draft,
            focus: cx.focus_handle(),
            opener,
            previous,
            moved: false,
            sent: None,
            editable: true,
        });
        cx.notify();
    }

    /// The new title and the one that it replaces, if there is a change to send.
    fn send_title(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, String)> {
        if self.state.writes.phase().is_some() || self.state.ended {
            return None;
        }
        let current = self.state.summary.as_ref()?.title.clone();
        let rename = self.rename.as_mut()?;
        let title = rename.draft.borrow().trim().to_owned();
        if title == current {
            self.close_rename(window, cx);
            return None;
        }
        if title.is_empty() {
            return None;
        }
        // Another person changed it. The next Save replaces their title.
        rename.moved = current != rename.previous;
        if rename.moved {
            rename.previous = current;
            cx.notify();
            return None;
        }
        rename.sent = Some(title.clone());
        // The button can go away with this action. The keys stay in the dialog.
        window.focus(&rename.focus, cx);
        Some((title, rename.previous.clone()))
    }

    fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rename) = self.rename.take() {
            // A native field keeps the keyboard of the system until the viewer takes it.
            (self.host.focus_native)(window);
            if let Some(focus) = rename.opener {
                window.focus(&focus, cx);
            }
        }
        cx.notify();
    }

    /// Closes the dialog when GitHub has the new title.
    pub(super) fn sync_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self.state.edit_phase(Field::Title, None).is_some();
        let Some(rename) = &mut self.rename else {
            return;
        };
        let title = self.state.summary.as_ref().map(|summary| &summary.title);
        if !pending && rename.sent.is_some() && rename.sent.as_ref() == title {
            self.close_rename(window, cx);
        } else if rename.editable == pending {
            rename.editable = !pending;
            rename.field.set_enabled(rename.editable, cx);
        }
    }

    pub(super) fn rename_overlay(&self, p: Palette) -> Option<Stateful<Div>> {
        let rename = self.rename.as_ref()?;
        let id = self.id;
        let phase = self.state.edit_phase(Field::Title, None);
        // A message from before the change was sent is not about it.
        let message = self.state.writes.message.clone();
        let message = message.filter(|_| {
            rename.sent.is_some() && (self.state.writes.failed || phase == Some(Phase::Uncertain))
        });
        let moved = rename
            .moved
            .then(|| format!("The title changed on GitHub: {}", rename.previous));
        let message = moved.or(message).map(|message| {
            let message = SharedString::from(message);
            let line = div().text_color(p.danger).child(message.clone());
            live_alert("viewer-rename-message", message, line)
        });
        let working = matches!(phase, Some(Phase::Sending | Phase::Checking));
        let actions = gh_design_system::row()
            .justify_end()
            .gap_2()
            .children(working.then(|| spinner("viewer-rename-progress", "Saving the title", p)))
            .child(button(
                "viewer-rename-cancel",
                if phase.is_none() { "Cancel" } else { "Close" },
                ButtonStyle::Regular,
                true,
                p,
                move |_, cx| cancel(id, cx),
            ))
            .child(button(
                "viewer-rename-save",
                "Save",
                ButtonStyle::Primary,
                self.state.writes.phase().is_none() && !self.state.ended,
                p,
                move |_, cx| submit(id, cx),
            ));
        rename.field.set_background(p.content);
        let card = column()
            .id("viewer-rename-card")
            .role(Role::Dialog)
            .aria_label("Edit pull request title")
            .key_context(SHEET)
            .track_focus(&rename.focus)
            .on_action(move |_: &SheetCancel, _, cx| cancel(id, cx))
            .capture_action({
                let focus = rename.focus.clone();
                move |_: &Tab, window, cx| step(&focus, false, window, cx)
            })
            .capture_action({
                let focus = rename.focus.clone();
                move |_: &BackTab, window, cx| step(&focus, true, window, cx)
            })
            .child(
                div()
                    .text_size(px(typography::PAGE_TITLE))
                    .child("Edit pull request title"),
            )
            .child(
                div()
                    .key_context(RENAME)
                    .on_action(move |_: &RenameSubmit, _, cx| submit(id, cx))
                    .h(px(28.))
                    .child(rename.field.view()),
            )
            .children(message)
            .child(actions);
        Some(dialog("viewer-rename", card, 520., p))
    }
}

#[cfg(test)]
mod tests;
