use super::activation::{Availability, activate, surface, tooltip};
use super::buttons::glyph;
use crate::Palette;
use gpui::{
    App, ElementId, FocusHandle, IntoElement, MouseButton, Role, SharedString, Window, div,
    prelude::*, px,
};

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
    StepperArrows {
        id: id.into(),
        title: title.into(),
        can_increase,
        can_decrease,
        palette: p,
        change,
    }
}

#[derive(IntoElement)]
struct StepperArrows<F: Fn(Step, &mut App) + Clone + 'static> {
    id: ElementId,
    title: SharedString,
    can_increase: bool,
    can_decrease: bool,
    palette: Palette,
    change: F,
}

impl<F: Fn(Step, &mut App) + Clone + 'static> RenderOnce for StepperArrows<F> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            title,
            can_increase,
            can_decrease,
            palette: p,
            change,
        } = self;
        let handles = window.with_global_id(id.clone(), |_, window| {
            window.use_state(cx, |_, cx| (cx.focus_handle(), cx.focus_handle()))
        });
        let (up, down) = handles.read(cx);
        let arrow = |id, verb, symbol, fallback, enabled, direction, focus: &FocusHandle| {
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
            // A disabled arrow only needs a dispatch path while it still owns focus.
            let view = if enabled || focus.is_focused(window) {
                view.track_focus(&focus.clone().tab_stop(enabled))
            } else {
                view
            };
            let view = if enabled {
                view
            } else {
                view.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            };
            Availability::new(tooltip(view, label, p), enabled)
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
                up,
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
                down,
            ))
            .relative()
    }
}
