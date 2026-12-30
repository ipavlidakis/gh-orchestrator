//! The sheets that the viewer draws: a comment, a reply, a review, and the question
//! before a merge change. A system with a native sheet does not use it.

use super::*;
use crate::commands::commands;
use crate::review::{Phase, Target};
use gh_design_system::{
    ButtonStyle, TextField, TextFieldKind, TextFieldModel, button, column, live_alert, live_status,
    radius, spinner, typography,
};
use gpui::{Entity, Focusable, SharedString, rgba};
use serde_json::{Value, json};

mod merge;
mod review;

gpui::actions!(gh_viewer_sheet, [SheetCancel, SheetSubmit]);

/// The key context of the sheet.
pub const SHEET: &str = "ViewerSheet";

pub(super) struct Sheet {
    generation: u64,
    editable: bool,
    field: Entity<TextField>,
    focus: FocusHandle,
    /// The question before the review is dropped.
    pub(super) discarding: bool,
    /// Where the keyboard was before.
    previous: Option<FocusHandle>,
}

impl Viewer {
    /// Opens, updates and closes the sheet as the draft in the state says.
    pub(super) fn sync_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.state.writes.composer.clone();
        let shown = self.host.drawn
            && matches!(
                target,
                Some(
                    Target::Comment
                        | Target::Reply(_)
                        | Target::Line { .. }
                        | Target::Review
                        | Target::Merge(_)
                )
            );
        let Some(target) = target.filter(|_| shown) else {
            if let Some(focus) = self.sheet.take().and_then(|sheet| sheet.previous) {
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
            }
            return;
        };
        let generation = self.state.writes.composer_epoch;
        if self
            .sheet
            .as_ref()
            .is_none_or(|sheet| sheet.generation != generation)
        {
            let previous = match self.sheet.take() {
                Some(sheet) => sheet.previous,
                None => window.focused(cx),
            };
            let value = self.state.writes.body(&target).to_owned();
            let review = target == Target::Review;
            let sheet = self.new_sheet(generation, value, review, previous, cx);
            // A merge sheet has no text: the card takes the keys, and Return says no.
            let focus = match target {
                Target::Merge(_) => sheet.focus.clone(),
                _ => sheet.field.focus_handle(cx),
            };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
            self.sheet = Some(sheet);
        }
        let editable = self.state.writes.phase().is_none();
        if let Some(sheet) = &mut self.sheet
            && sheet.editable != editable
        {
            sheet.editable = editable;
            sheet
                .field
                .update(cx, |field, cx| field.set_enabled(editable, cx));
        }
    }

    fn new_sheet(
        &self,
        generation: u64,
        value: String,
        review: bool,
        previous: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Sheet {
        let (id, app) = (self.id, cx.to_async());
        let send = move |action: Value| {
            app.update(|cx| sheet_action(id, generation, action, cx));
        };
        let submit = send.clone();
        let model = TextFieldModel {
            kind: TextFieldKind::Text,
            label: if review { "Leave a comment" } else { "Comment" }.into(),
            placeholder: if review {
                "Leave a comment"
            } else {
                "Write a comment"
            }
            .into(),
            value,
        };
        let field = cx.new(|cx| {
            TextField::area(
                &model,
                Box::new(move |body| send(json!({"kind":"edit","body":body}))),
                Box::new(move |body| {
                    submit(json!({"kind":"edit","body":body}));
                    submit(json!({"kind":"submit"}));
                }),
                cx,
            )
        });
        Sheet {
            generation,
            editable: true,
            field,
            focus: cx.focus_handle(),
            discarding: false,
            previous,
        }
    }

    /// Takes the text of the open sheet into the draft now.
    pub(super) fn flush_sheet(&mut self, cx: &App) {
        if let Some(sheet) = &self.sheet
            && sheet.generation == self.state.writes.composer_epoch
        {
            let body = sheet.field.read(cx).value().to_owned();
            self.state.writes.edit_body(body);
        }
    }

    pub(super) fn sheet_overlay(
        &self,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let sheet = self.sheet.as_ref()?;
        let model = crate::sheet::sheet(&self.state);
        let formal = self.state.writes.composer == Some(Target::Review);
        if formal && sheet.discarding {
            return Some(self.discard_question(sheet, p, cx));
        }
        let text = |key: &str| {
            model[key]
                .as_str()
                .map(|text| SharedString::from(text.to_owned()))
        };
        let (id, generation) = (self.id, sheet.generation);
        // The `edited` call of the editor comes a step late, so an action takes the text
        // from the editor first.
        let act = |kind: &'static str| {
            let field = sheet.field.clone();
            move |cx: &mut App| {
                let body = field.read(cx).value().to_owned();
                sheet_action(id, generation, json!({"kind":"edit","body":body}), cx);
                sheet_action(id, generation, json!({"kind":kind}), cx);
            }
        };
        let send = |kind: &'static str| {
            let (focus, act) = (sheet.focus.clone(), act(kind));
            move |window: &mut Window, cx: &mut App| {
                // The button can go away with this action. The keys stay in the sheet.
                window.focus(&focus, cx);
                act(cx);
            }
        };
        let remove = |annotation: String| {
            let focus = sheet.focus.clone();
            move |window: &mut Window, cx: &mut App| {
                // Its row goes away.
                window.focus(&focus, cx);
                let action = json!({"kind": "remove-annotation", "id": annotation});
                sheet_action(id, generation, action, cx);
            }
        };
        let on = |key: &str| model[key].as_bool() == Some(true);
        if matches!(self.state.writes.composer, Some(Target::Merge(_))) {
            return Some(merge::question(&model, &sheet.focus, &send, p));
        }
        let title = text("title").unwrap_or_default();
        let message = text("message").filter(|message| !message.is_empty());
        let message = message.map(|message| {
            let color = if self.state.writes.failed {
                p.danger
            } else {
                p.secondary
            };
            let line = div().text_color(color).child(message.clone());
            if self.state.writes.failed || self.state.writes.phase() == Some(Phase::Uncertain) {
                live_alert("viewer-sheet-message", message, line)
            } else {
                live_status("viewer-sheet-message", message, line)
            }
        });
        let actions = gh_design_system::row()
            .justify_end()
            .gap_2()
            .children(on("working").then(|| {
                spinner(
                    "viewer-sheet-progress",
                    if formal {
                        "Submitting the review"
                    } else {
                        "Sending the comment"
                    },
                    p,
                )
            }))
            .children(self.discard_button(&model, formal, p, cx))
            .child(
                div()
                    .id("viewer-sheet-markdown")
                    .role(Role::Label)
                    .aria_label("Markdown supported")
                    .flex_1()
                    .text_size(px(typography::CAPTION))
                    .text_color(p.secondary)
                    .child("Markdown supported"),
            )
            .child(button(
                "viewer-sheet-cancel",
                if on("editable") { "Cancel" } else { "Close" },
                ButtonStyle::Regular,
                true,
                p,
                send("dismiss"),
            ))
            .children(on("check").then(|| {
                button(
                    "viewer-sheet-check",
                    "Check on GitHub…",
                    ButtonStyle::Regular,
                    true,
                    p,
                    send("check"),
                )
            }))
            .children(on("add").then(|| {
                button(
                    "viewer-sheet-add",
                    "Add to review",
                    ButtonStyle::Regular,
                    on("canSubmit"),
                    p,
                    send("add-annotation"),
                )
            }))
            .child(button(
                "viewer-sheet-submit",
                text("submit").unwrap_or_default(),
                ButtonStyle::Primary,
                on("canSubmit"),
                p,
                send("submit"),
            ));
        let card = column()
            .id("viewer-sheet-card")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .key_context(SHEET)
            .track_focus(&sheet.focus)
            .on_action({
                let dismiss = act("dismiss");
                move |_: &SheetCancel, _, cx| dismiss(cx)
            })
            // The text field takes the key itself. This one is for the rest of the sheet.
            .on_action({
                let submit = act("submit");
                move |_: &SheetSubmit, _, cx| submit(cx)
            })
            // Before the text, which moves the focus through the whole window itself.
            .capture_action({
                let focus = sheet.focus.clone();
                move |_: &Tab, window, cx| step(&focus, false, window, cx)
            })
            .capture_action({
                let focus = sheet.focus.clone();
                move |_: &BackTab, window, cx| step(&focus, true, window, cx)
            })
            .child(div().text_size(px(typography::PAGE_TITLE)).child(title))
            .children(text("context").map(|context| div().text_color(p.secondary).child(context)))
            .child(
                div()
                    .h(px(if formal { 140. } else { 220. }))
                    .child(sheet.field.clone()),
            )
            .children(
                formal
                    .then(|| review::pending(&model, p, &remove))
                    .flatten(),
            )
            .children(formal.then(|| review::outcome(&model, id, generation, p)))
            .children(message)
            .children(review::revision_buttons(&model, p, &send))
            .child(actions);
        Some(dialog("viewer-sheet", card, 560., p))
    }
}

/// A card over a scrim that covers the viewer.
pub(super) fn dialog(
    id: &'static str,
    card: Stateful<Div>,
    width: f32,
    p: Palette,
) -> Stateful<Div> {
    let card = card
        .w(px(width))
        .max_w_full()
        .gap_3()
        .p_4()
        .bg(p.content)
        .border_1()
        .border_color(p.border)
        .rounded(px(radius::SETTINGS_CARD))
        .shadow_lg();
    div()
        .id(id)
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(rgba(0x0000_0066))
        // Nothing under the card takes the pointer.
        .occlude()
        .child(card)
}

fn sheet_action(id: u64, generation: u64, value: Value, cx: &mut App) {
    let action = commands(cx).sheet_action.clone();
    // A button and a key run while the window updates, and the action updates it too.
    cx.defer(move |cx| action(id, generation, value, cx));
}

/// Tab stays in the sheet: it passes over the stops of the page.
pub(super) fn step(focus: &FocusHandle, backwards: bool, window: &mut Window, cx: &mut App) {
    cx.stop_propagation();
    // ponytail: walks the whole tab order of the window. A focus trap in GPUI would
    // replace it.
    for _ in 0..1000 {
        if backwards {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        if focus.contains_focused(window, cx) && !focus.is_focused(window) {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
