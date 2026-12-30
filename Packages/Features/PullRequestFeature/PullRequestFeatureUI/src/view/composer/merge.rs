//! The question before a merge, or before a change of auto-merge. Only its own button
//! says yes, and no key reaches that button without going to it.

use super::super::question::Card;
use super::*;

pub(super) fn question<F: Fn(&mut Window, &mut App) + Clone + 'static>(
    model: &Value,
    focus: &FocusHandle,
    send: &dyn Fn(&'static str) -> F,
    p: Palette,
) -> Stateful<Div> {
    let text = |key: &str| model[key].as_str().unwrap_or_default().to_owned();
    let on = |key: &str| model[key].as_bool() == Some(true);
    let message = SharedString::from(text("message"));
    let line = div().text_color(p.secondary).child(message.clone());
    let body = column()
        .gap_2()
        .children((!message.is_empty()).then(|| live_status("viewer-sheet-message", message, line)))
        .children(
            on("working").then(|| spinner("viewer-sheet-progress", "Sending the merge change", p)),
        );
    let check = on("check").then(|| {
        button(
            "viewer-sheet-check",
            "Check on GitHub…",
            ButtonStyle::Regular,
            true,
            p,
            send("check"),
        )
        .into_any_element()
    });
    let yes = button(
        "viewer-sheet-submit",
        text("submit"),
        ButtonStyle::Primary,
        on("canSubmit"),
        p,
        send("submit"),
    );
    Card {
        ids: ["viewer-sheet", "viewer-sheet-card"],
        title: &text("title"),
        detail: &text("context"),
        focus,
        cancel: [
            "viewer-sheet-cancel",
            if on("editable") { "Cancel" } else { "Close" },
        ],
        no: send("dismiss"),
        body: Some(body.into_any_element()),
        aside: check,
        yes: yes.into_any_element(),
    }
    .show(p)
}
