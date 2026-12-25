use super::activation::{Availability, activate, surface, tooltip};
use super::buttons::glyph;
use crate::Palette;
use gpui::{App, ElementId, Role, SharedString, div, prelude::*, px};

/// A change requested by the stepper. The caller owns the value and bounds.
#[derive(Clone, Copy)]
pub enum Step {
    Increase,
    Decrease,
}

/// The up and down targets of a stepper. Disable each target at its bound.
/// Pair the arrows with the caller's value display or numeric field.
pub fn stepper_arrows(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    can_increase: bool,
    can_decrease: bool,
    p: Palette,
    change: impl Fn(Step, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let title = title.into();
    let arrow = |id, verb, symbol, fallback, enabled, direction| {
        let label: SharedString = format!("{verb} {title}").into();
        let change = change.clone();
        let view = surface(p)
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .w_full()
            .h(px(11.))
            .rounded(px(3.))
            .border_color(p.foreground.opacity(0.))
            .child(glyph(symbol, fallback, p.secondary, 8.));
        let view = activate(view, enabled, true, p.card, p, move |_, cx| {
            change(direction, cx)
        });
        // Keep the focused arrow in GPUI's dispatch path when it reaches a bound.
        // Tab traversal still skips the disabled arrow when entering the stepper.
        let view = view.focusable().tab_stop(enabled);
        Availability(tooltip(view, label, p), enabled)
    };
    surface(p)
        .id(id)
        .role(Role::Group)
        .aria_label(title.clone())
        .flex_col()
        .justify_start()
        .w(px(20.))
        .h(px(24.))
        .rounded(px(5.))
        .child(arrow(
            "up",
            "Increase",
            "chevron.up",
            "⌃",
            can_increase,
            Step::Increase,
        ))
        .child(
            div()
                .absolute()
                .top(px(11.))
                .left(px(2.))
                .right(px(2.))
                .h(px(1.))
                .bg(p.border),
        )
        .child(arrow(
            "down",
            "Decrease",
            "chevron.down",
            "⌄",
            can_decrease,
            Step::Decrease,
        ))
        .relative()
}
