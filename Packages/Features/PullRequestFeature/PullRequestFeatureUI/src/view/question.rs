//! The card that asks before something goes away: a comment, a draft, a review, or
//! the work on a pull request. It is drawn here, because the prompt of GPUI on Linux
//! takes no keys.

use super::composer::{SHEET, SheetCancel, dialog, step};
use super::*;
use gh_design_system::{ButtonStyle, Press, button, column, typography};
use gpui::AnyElement;

pub(super) struct Card<'a, No> {
    /// The ids of the overlay and of the card on it.
    pub ids: [&'static str; 2],
    pub title: &'a str,
    pub detail: &'a str,
    pub focus: &'a FocusHandle,
    /// The id and the title of the button that answers no.
    pub cancel: [&'static str; 2],
    pub no: No,
    /// What stands between the detail and the buttons.
    pub body: Option<AnyElement>,
    /// A button on the other side of the two answers.
    pub aside: Option<AnyElement>,
    /// The button that answers yes.
    pub yes: AnyElement,
}

impl<No: Fn(&mut Window, &mut App) + Clone + 'static> Card<'_, No> {
    /// The card has the focus. Escape and Return on it answer no, so no key answers
    /// yes without first going to its button.
    pub fn show(self, p: Palette) -> Stateful<Div> {
        let Self {
            title,
            detail,
            no,
            focus,
            ..
        } = self;
        let [id, cancel] = self.cancel;
        let actions = gh_design_system::row()
            .justify_end()
            .gap_2()
            .when_some(self.aside, |row, aside| {
                row.child(aside).child(div().flex_1())
            })
            .child(button(
                id,
                cancel,
                ButtonStyle::Regular,
                true,
                p,
                no.clone(),
            ))
            .child(self.yes);
        let card = column()
            .id(self.ids[1])
            .text_size(px(typography::BODY))
            .role(Role::AlertDialog)
            .aria_label(format!("{title} {detail}"))
            .key_context(SHEET)
            .track_focus(focus)
            .on_action({
                let no = no.clone();
                move |_: &SheetCancel, window, cx| no(window, cx)
            })
            .on_action(move |_: &Press, window, cx| no(window, cx))
            .capture_action({
                let focus = focus.clone();
                move |_: &Tab, window, cx| step(&focus, false, window, cx)
            })
            .capture_action({
                let focus = focus.clone();
                move |_: &BackTab, window, cx| step(&focus, true, window, cx)
            })
            .child(
                div()
                    .text_size(px(typography::PAGE_TITLE))
                    .child(title.to_owned()),
            )
            .child(div().text_color(p.secondary).child(detail.to_owned()))
            .children(self.body)
            .child(actions);
        dialog(self.ids[0], card, 420., p)
    }
}
