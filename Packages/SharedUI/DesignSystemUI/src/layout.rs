use crate::{Palette, live_alert, live_status, quiet_status, radius, typography};
use gpui::{Div, ElementId, FontWeight, Rgba, SharedString, div, prelude::*, px, rgb};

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

/// A line that reports progress or a result. A screen reader reads it out.
pub fn status_line(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    size: f32,
    color: Rgba,
) -> Div {
    let text = text.into();
    div().child(live_status(id, text.clone(), label(text, size, color)))
}

/// A line that reports a failure.
pub fn alert_line(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    size: f32,
    color: Rgba,
) -> Div {
    let text = text.into();
    div().child(live_alert(id, text.clone(), label(text, size, color)))
}

/// A line that reports progress. It is read out only where nothing is on the screen yet.
pub fn progress_line(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    over_data: bool,
    size: f32,
    color: Rgba,
) -> Div {
    let text = text.into();
    let line = label(text.clone(), size, color);
    div().child(if over_data {
        quiet_status(id, text, line)
    } else {
        live_status(id, text, line)
    })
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

/// A GitHub label in its own colour, given as 24-bit RGB.
pub fn label_tag(name: impl Into<SharedString>, color: u32) -> Div {
    label(name, typography::CAPTION, label_text(color))
        .font_weight(FontWeight::MEDIUM)
        .max_w_full()
        .truncate()
        .px(px(7.))
        .rounded_full()
        .bg(rgb(color))
}

/// Black or white, whichever GitHub picks for a label of this color.
fn label_text(color: u32) -> Rgba {
    let [_, red, green, blue] = color.to_be_bytes().map(f32::from);
    let lightness = (red * 0.2126 + green * 0.7152 + blue * 0.0722) / 255.;
    rgb(if lightness > 0.453 {
        0x000000
    } else {
        0xffffff
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_text_matches_github_on_its_default_labels() {
        for (color, text) in [
            (0xd73a4a, 0xffffff),
            (0xa2eeef, 0x000000),
            (0x0075ca, 0xffffff),
        ] {
            assert_eq!(label_text(color), rgb(text), "{color:06x}");
        }
    }
}
