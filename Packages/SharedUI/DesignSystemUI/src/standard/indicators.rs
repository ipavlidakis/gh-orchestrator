use super::buttons::glyph;
use crate::Palette;
use gpui::{ElementId, FontWeight, Role, SharedString, div, prelude::*, px};

/// The meaning of a status, paired with a symbol and the caller's visible text.
#[derive(Clone, Copy)]
pub enum StatusTone {
    Success,
    Warning,
    Danger,
    Neutral,
}

/// A read-only status with a symbol and visible text in both appearances.
pub fn status_chip(
    id: impl Into<ElementId>,
    status: impl Into<SharedString>,
    tone: StatusTone,
    p: Palette,
) -> impl IntoElement {
    let text = status.into();
    let (symbol, fallback, tint) = match tone {
        StatusTone::Success => ("checkmark", "✓", p.success),
        StatusTone::Warning => ("exclamationmark.triangle", "!", p.warning),
        StatusTone::Danger => ("xmark.circle", "×", p.danger),
        StatusTone::Neutral => ("circle", "○", p.secondary),
    };
    div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(18.))
        .px(px(6.))
        .rounded_full()
        .bg(tint.opacity(0.14))
        .text_color(tint)
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .child(glyph(symbol, fallback, tint, 10.))
        .child(text)
}

/// A read-only count. Name the items the count describes for accessibility.
pub fn badge(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    count: u64,
    p: Palette,
) -> impl IntoElement {
    let text = count.to_string();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(name)
        .aria_value(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(16.))
        .min_w(px(18.))
        .px(px(5.))
        .rounded_full()
        .bg(p.foreground.opacity(0.08))
        .text_color(p.secondary)
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

/// A read-only determinate progress bar. `fraction` is clamped to 0–1.
/// The element fills the available width.
pub fn progress_bar(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    fraction: f32,
    p: Palette,
) -> impl IntoElement {
    let fraction = if fraction.is_nan() {
        0.
    } else {
        fraction.clamp(0., 1.)
    };
    div()
        .id(id)
        .role(Role::ProgressIndicator)
        .aria_label(name)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(1.)
        .aria_numeric_value(fraction.into())
        .w_full()
        .h(px(20.))
        .flex()
        .items_center()
        .child(
            div()
                .w_full()
                .h(px(8.))
                .rounded_full()
                .bg(p.foreground.opacity(0.08))
                .child(
                    div()
                        .w(gpui::relative(fraction))
                        .h_full()
                        .rounded_full()
                        .bg(p.accent),
                ),
        )
}
