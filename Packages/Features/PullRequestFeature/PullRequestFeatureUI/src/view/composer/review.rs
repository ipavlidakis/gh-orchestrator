//! The parts of the sheet that finishes a review.

use super::*;
use crate::view::question::Card;
use gh_design_system::{Press, Radio, label, radio_group, typography};
use gpui::AnyElement;

/// The choices "Comment", "Approve" and "Request changes".
pub(super) fn outcome(model: &Value, id: u64, generation: u64, p: Palette) -> AnyElement {
    let choices = model["review"]["choices"].as_array().cloned();
    let choices = choices.unwrap_or_default();
    let radios: Vec<_> = choices
        .iter()
        .map(|choice| {
            let text = |key: &str| choice[key].as_str().unwrap_or_default().to_owned();
            Radio {
                title: text("title").into(),
                detail: text("detail").into(),
                enabled: choice["enabled"] == true,
            }
        })
        .collect();
    let selected = choices
        .iter()
        .position(|choice| choice["event"] == model["review"]["event"])
        .unwrap_or_default();
    radio_group(
        "viewer-review-outcome",
        "Review outcome",
        &radios,
        selected,
        model["editable"] == true,
        p,
        move |index, cx| {
            let event = choices[index]["event"].clone();
            let action = json!({"kind": "event", "event": event});
            sheet_action(id, generation, action, cx);
        },
    )
}

/// The comments that go out with the review, each with its Delete.
pub(super) fn pending<F>(
    model: &Value,
    p: Palette,
    remove: &impl Fn(String) -> F,
) -> Option<Stateful<Div>>
where
    F: Fn(&mut Window, &mut App) + Clone + 'static,
{
    let comments = model["review"]["pending"].as_array()?;
    if comments.is_empty() {
        return None;
    }
    let editable = model["editable"] == true;
    let rows = comments.iter().map(|comment| {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let (path, line) = (text(&comment["path"]), text(&comment["line"]));
        let id = text(&comment["comment"]["id"]);
        let place = format!("{path} · {line}");
        let delete = gh_design_system::button_with_accessible_name(
            SharedString::from(format!("viewer-pending-delete:{id}")),
            "Delete",
            format!("Delete pending comment, {path}, {line}"),
            ButtonStyle::Small,
            editable,
            p,
            remove(id),
        );
        column()
            .gap_1()
            .child(
                gh_design_system::row()
                    .gap_2()
                    .child(label(place, typography::METADATA, p.secondary).flex_1())
                    .child(delete),
            )
            .child(div().child(text(&comment["comment"]["body"])))
    });
    let title = match comments.len() {
        1 => "1 pending comment".to_owned(),
        count => format!("{count} pending comments"),
    };
    Some(
        column()
            .id("viewer-review-pending")
            .role(Role::Group)
            .aria_label(title.clone())
            // Its own scroll, so that Submit stays in a small window.
            .max_h(px(160.))
            .overflow_y_scroll()
            .gap_2()
            .child(label(title, typography::METADATA, p.foreground))
            .children(rows),
    )
}

/// What to do after the pull request changed under the review.
pub(super) fn revision_buttons<F>(
    model: &Value,
    p: Palette,
    send: &impl Fn(&'static str) -> F,
) -> Option<Div>
where
    F: Fn(&mut Window, &mut App) + Clone + 'static,
{
    let buttons = [
        (
            "stale",
            "viewer-review-refresh",
            "Refresh revision",
            "refresh",
        ),
        (
            "useRevision",
            "viewer-review-use",
            "Use current revision",
            "use-revision",
        ),
    ];
    let shown: Vec<_> = buttons
        .into_iter()
        .filter(|row| model[row.0] == true)
        .map(|(_, id, title, kind)| button(id, title, ButtonStyle::Regular, true, p, send(kind)))
        .collect();
    (!shown.is_empty()).then(|| gh_design_system::row().gap_2().children(shown))
}

impl Viewer {
    pub(super) fn discard_button(
        &self,
        model: &Value,
        formal: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !formal || model["review"]["canDiscard"] != true {
            return None;
        }
        let ask = self.set_discarding(true, cx);
        Some(button(
            "viewer-review-discard",
            "Discard review",
            ButtonStyle::Regular,
            true,
            p,
            ask,
        ))
    }

    fn set_discarding(
        &self,
        discarding: bool,
        cx: &mut Context<Self>,
    ) -> impl Fn(&mut Window, &mut App) + Clone + 'static + use<> {
        let viewer = cx.entity().downgrade();
        move |window: &mut Window, cx: &mut App| {
            viewer
                .update(cx, |viewer, cx| {
                    if let Some(sheet) = &mut viewer.sheet {
                        sheet.discarding = discarding;
                        // The question takes the keys, and gives them back to the text.
                        let focus = if discarding {
                            sheet.focus.clone()
                        } else {
                            sheet.field.focus_handle(cx)
                        };
                        window.focus(&focus, cx);
                        cx.notify();
                    }
                })
                .ok();
        }
    }

    pub(super) fn discard_question(
        &self,
        sheet: &Sheet,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let keep = self.set_discarding(false, cx);
        let (id, generation) = (self.id, sheet.generation);
        let title = "Discard this review?";
        let comments = match self.state.writes.formal.annotations.len() {
            0 => "Your review comment".to_owned(),
            1 => "Your review and 1 pending comment".to_owned(),
            count => format!("Your review and {count} pending comments"),
        };
        let detail = format!(
            "{comments} will be deleted. Nothing has been sent to GitHub, and you can\u{2019}t undo this."
        );
        let yes = button(
            "viewer-review-drop",
            "Discard review",
            ButtonStyle::Primary,
            true,
            p,
            move |_, cx| sheet_action(id, generation, json!({"kind": "discard"}), cx),
        );
        Card {
            ids: ["viewer-review-discard", "viewer-review-discard-card"],
            title,
            detail: &detail,
            focus: &sheet.focus,
            cancel: ["viewer-review-keep", "Cancel"],
            no: keep,
            body: None,
            aside: None,
            yes: yes.into_any_element(),
        }
        .show(p)
    }
}
