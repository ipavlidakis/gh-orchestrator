use crate::{Palette, radius, typography};
use gpui::{Div, FontWeight, Rgba, SharedString, div, prelude::*, px};

pub fn row() -> Div {
    div().flex().items_center().gap_2().flex_none()
}

pub fn column() -> Div {
    div().flex().flex_col().gap_2()
}

pub fn label(text: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div()
        .text_size(px(size))
        .text_color(color)
        .child(text.into())
}

pub fn card(p: Palette) -> Div {
    column()
        .rounded(px(radius::SETTINGS_CARD))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .p(px(12.))
}

pub fn chip(text: &str, color: Rgba) -> Div {
    label(text.to_owned(), typography::COMPACT_METADATA, color)
        .px_2()
        .py(px(2.))
        .rounded(px(radius::CONTROL))
        .bg(color.opacity(0.14))
}

pub fn separator(p: Palette) -> Div {
    div().h(px(1.)).bg(p.border)
}

pub fn group(title: &str, p: Palette) -> Div {
    column()
        .gap_2()
        .child(
            label(title.to_uppercase(), typography::METADATA, p.secondary)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(div().h(px(1.)).bg(p.border))
}

pub fn setting_row(title: &str, subtitle: &str, p: Palette) -> Div {
    let title: SharedString = title.to_owned().into();
    let subtitle: SharedString = subtitle.to_owned().into();
    row()
        .min_h(px(39.))
        .px(px(14.))
        .py(px(4.))
        .bg(p.card)
        .rounded(px(radius::BUTTON))
        .child(
            column()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(label(title, typography::BODY, p.foreground).font_weight(FontWeight::MEDIUM))
                .when(!subtitle.is_empty(), |title| {
                    title.child(label(subtitle, typography::COMPACT_METADATA, p.secondary))
                }),
        )
}
