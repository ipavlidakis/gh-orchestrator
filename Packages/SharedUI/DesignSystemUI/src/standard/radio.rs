use super::activation::{Availability, activate, focus_ring, surface};
use crate::{Palette, primary_fill, typography};
use gpui::{AnyElement, App, ElementId, Role, SharedString, Toggled, div, prelude::*, px, rgb};

/// One choice of a `radio_group`.
pub struct Radio {
    pub title: SharedString,
    /// What the choice does, or why it is not available.
    pub detail: SharedString,
    pub enabled: bool,
}

/// Choices one below the other. Tab enters the group once, the arrow keys select the
/// next choice that is available, and a click selects a choice.
pub fn radio_group(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    choices: &[Radio],
    selected: usize,
    enabled: bool,
    p: Palette,
    change: impl Fn(usize, &mut App) + Clone + 'static,
) -> AnyElement {
    let transparent = p.foreground.opacity(0.);
    let open: Vec<_> = (0..choices.len())
        .filter(|&index| choices[index].enabled)
        .collect();
    let mut group = div()
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(title.into())
        .flex()
        .flex_col()
        .px_1()
        .rounded(px(6.))
        // The focus ring is a shadow, so a clear group would show it as a block.
        .bg(p.content);
    if enabled {
        let change = change.clone();
        group = focus_ring(group.focusable().tab_stop(true), p.accent).on_key_down(
            move |event, _, cx| {
                if event.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" | "left" => open.iter().rev().find(|&&index| index < selected),
                    "down" | "right" => open.iter().find(|&&index| index > selected),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(&next) = next {
                    change(next, cx);
                }
            },
        );
    }
    for (index, choice) in choices.iter().enumerate() {
        let on = index == selected;
        let available = enabled && choice.enabled;
        let choose = change.clone();
        // The border of a card is too faint for a small empty circle.
        let dot = surface(p)
            .size(px(14.))
            .rounded_full()
            .border_color(p.secondary);
        let dot = dot.when(on, |dot| {
            dot.bg(primary_fill())
                .border_color(primary_fill())
                .child(div().size(px(6.)).rounded_full().bg(rgb(0xffffff)))
        });
        let text = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(choice.title.clone()),
            )
            .child(
                div()
                    .text_size(px(typography::METADATA))
                    .text_color(p.secondary)
                    .child(choice.detail.clone()),
            );
        let view = div()
            .id(index)
            .role(Role::RadioButton)
            .aria_label(SharedString::from(format!(
                "{}. {}",
                choice.title, choice.detail
            )))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .gap_2()
            .py_1()
            .border_1()
            .border_color(transparent)
            .bg(transparent)
            .child(dot.mt(px(2.)))
            .child(text);
        group = group.child(Availability::new(
            activate(view, available, false, transparent, p, move |_, cx| {
                choose(index, cx);
            }),
            available,
        ));
    }
    Availability::new(group, enabled).into_any_element()
}
