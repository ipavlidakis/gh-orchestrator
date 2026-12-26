use crate::{Palette, Press, icon::icon_image, label, radius, row, typography};
use gpui::{
    AccessibleAction, App, Div, ElementId, FontWeight, Rgba, Role, SharedString, Stateful, Toggled,
    Window, div, prelude::*, px,
};

pub fn control(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let text = text.into();
    button(id, text.clone(), p, true, move |_, cx| {
        cx.defer(action.clone())
    })
    .child(text)
}

/// A button whose contents are composed by the caller.
pub fn row_control(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    inset_row_control(id, label, "row-control", p, action).justify_start()
}

pub fn inset_row_control(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    group: &'static str,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    button(id, label.into(), p, false, move |_, cx| {
        cx.defer(action.clone())
    })
    .border_color(p.foreground.opacity(0.))
    .relative()
    .group(group)
    .child(row_highlight(group, false, p))
}

/// A visual highlight inset from the full-width interactive row.
pub fn row_highlight(group: &'static str, selected: bool, p: Palette) -> Stateful<Div> {
    div()
        .id(("row-highlight", usize::from(selected)))
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(4.))
        .right(px(4.))
        .rounded(px(6.))
        .when(selected, |fill| fill.bg(p.accent.opacity(0.13)))
        .when(!selected, |fill| {
            fill.group_hover(group, move |style| style.bg(p.accent.opacity(0.08)))
        })
}

pub(crate) fn control_in_window(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let text = text.into();
    button(id, text.clone(), p, true, move |window, cx| {
        window.defer(cx, action.clone());
    })
    .child(text)
}

pub fn icon_control(
    id: &'static str,
    text: SharedString,
    symbol: &'static str,
    tint: Rgba,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
    scale: f32,
) -> Stateful<Div> {
    let button = button(id, text.clone(), p, true, move |_, cx| {
        cx.defer(action.clone())
    });
    if let Some(image) = icon_image(symbol, tint, scale) {
        button
            .w(px(28.))
            .px_0()
            .border_color(p.foreground.opacity(0.))
            .child(image)
    } else {
        button.child(text)
    }
}

fn button(
    id: impl Into<ElementId>,
    text: SharedString,
    p: Palette,
    hover: bool,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    let mouse = action.clone();
    let keyboard = action.clone();
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(text)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(typography::COMPACT_METADATA))
        .font_weight(FontWeight::MEDIUM)
        .min_h(px(28.))
        .px_2()
        .rounded(px(radius::BUTTON))
        .border_1()
        .border_color(p.border)
        .when(hover, |control| {
            control.hover(move |style| style.bg(p.accent.opacity(0.08)))
        })
        .focus(move |style| style.border_color(p.accent))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            mouse(window, cx);
        })
        .on_action(move |_: &Press, window, cx| {
            cx.stop_propagation();
            keyboard(window, cx);
        })
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            action(window, cx);
        })
}

pub fn toggled(control: Stateful<Div>, on: bool, role: Role) -> Stateful<Div> {
    control
        .role(role)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
}

pub fn switch(
    id: &'static str,
    title: &'static str,
    on: bool,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> impl IntoElement {
    toggled(
        control(id, if on { "On" } else { "Off" }, p, action)
            .aria_label(title)
            .min_w(px(50.))
            .when(on, |button| {
                button.bg(p.accent.opacity(0.12)).text_color(p.accent)
            }),
        on,
        Role::Switch,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn stepper(
    id: &'static str,
    title: &'static str,
    value: i64,
    min: i64,
    max: i64,
    step: i64,
    unit: &str,
    change: impl Fn(i64, &mut App) + Clone + 'static,
    p: Palette,
) -> Div {
    let down = change.clone();
    row()
        .child(
            control(format!("{id}-down"), "−", p, move |cx| {
                down((value - step).max(min), cx)
            })
            .aria_label(format!("Decrease {title}")),
        )
        .child(
            label(format!("{value}{unit}"), typography::BODY, p.foreground)
                .min_w(px(40.))
                .text_center(),
        )
        .child(
            control(format!("{id}-up"), "+", p, move |cx| {
                change((value + step).min(max), cx)
            })
            .aria_label(format!("Increase {title}")),
        )
}
