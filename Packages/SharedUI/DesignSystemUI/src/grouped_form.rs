use crate::{Palette, column, label, row};
use gpui::{Div, FontWeight, SharedString, div, prelude::*, px};

/// A form row with a leading label and a caller-supplied trailing control.
pub fn form_row(
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    control: impl IntoElement,
    p: Palette,
) -> Div {
    row()
        .min_h(px(40.))
        .px(px(14.))
        .py(px(8.))
        .gap(px(12.))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(label(title, 13., p.foreground))
                .children(subtitle.map(|text| label(text, 11., p.secondary))),
        )
        .child(div().flex_none().child(control))
}

/// A single card with inset separators, a sentence-case title and an optional footer.
pub fn form_group(
    title: impl Into<SharedString>,
    rows: impl IntoIterator<Item = Div>,
    footer: Option<SharedString>,
    p: Palette,
) -> Div {
    let mut card = column()
        .gap_0()
        .rounded(px(10.))
        .border(px(0.5))
        .border_color(p.border)
        .bg(p.card);
    for (index, row) in rows.into_iter().enumerate() {
        if index > 0 {
            card = card.child(div().ml(px(14.)).h(px(1.)).bg(p.border));
        }
        card = card.child(row);
    }
    column()
        .gap(px(7.))
        .child(
            label(title, 13., p.foreground)
                .ml(px(2.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(card)
        .children(footer.map(|text| label(text, 11., p.secondary).ml(px(2.))))
}
