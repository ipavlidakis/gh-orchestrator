use super::activation::{Availability, activate, focus_ring, surface, tooltip};
use super::buttons::{glyph, primary_fill};
use super::indicators::badge;
use crate::{Palette, Press};
use gpui::{
    AnimationExt, App, ElementId, FontWeight, Role, SharedString, SpringAnimation, SpringConfig,
    Toggled, div, prelude::*, px, rgb,
};

/// A switch whose knob follows the caller's value, including external changes.
/// The callback requests the next value. The caller confirms by rendering it.
pub fn toggle_switch(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    on: bool,
    enabled: bool,
    p: Palette,
    change: impl Fn(bool, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let fill = if on {
        primary_fill()
    } else {
        p.card.blend(p.foreground.opacity(0.10))
    };
    let view = surface(p)
        .id(id)
        .role(Role::Switch)
        .aria_label(title)
        .aria_toggled(toggled(on))
        .w(px(54.))
        .h(px(24.))
        .relative()
        .rounded_full()
        .bg(fill)
        .child(
            div()
                .absolute()
                .top(px(1.))
                .w(px(32.))
                .h(px(20.))
                .rounded_full()
                .bg(rgb(0xffffff))
                .shadow_sm()
                .with_spring(
                    "knob",
                    SpringAnimation::new(SpringConfig::new(560., 47., 1.)).to(if on {
                        19.
                    } else {
                        1.
                    }),
                    |knob, left: f32| knob.left(px(left)),
                ),
        );
    Availability::new(
        activate(view, enabled, true, fill, p, move |_, cx| change(!on, cx)),
        enabled,
    )
}

/// A labeled checkbox for a Boolean value.
pub fn checkbox(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    p: Palette,
    change: impl Fn(bool, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let title = title.into();
    let transparent = p.foreground.opacity(0.);
    let box_fill = if checked { primary_fill() } else { p.card };
    let view = surface(p)
        .id(id)
        .role(Role::CheckBox)
        .aria_label(title.clone())
        .aria_toggled(toggled(checked))
        .h(px(16.))
        .justify_start()
        .gap(px(5.))
        .rounded(px(4.))
        .border_color(transparent)
        .bg(transparent)
        .text_size(px(13.))
        .child(
            surface(p)
                .size(px(16.))
                .rounded(px(4.))
                .bg(box_fill)
                .when(checked, |view| {
                    view.border_color(box_fill)
                        .child(glyph("checkmark", "✓", rgb(0xffffff), 10.))
                }),
        )
        .child(title);
    Availability::new(
        activate(view, enabled, true, transparent, p, move |_, cx| {
            change(!checked, cx);
        }),
        enabled,
    )
}

/// A labeled choice with an optional count.
pub struct Segment {
    pub title: SharedString,
    pub count: Option<u64>,
    /// The count covers only a part of the items. A plus sign follows it.
    pub more: bool,
    /// Something that waits in this segment. A dot shows it, and the name and tooltip say it.
    pub note: Option<SharedString>,
}

/// The regular and expanded bezel heights for a segmented control.
#[derive(Clone, Copy)]
pub enum SegmentSize {
    Regular,
    Large,
}

/// The current selection and availability of the segment group. An index past
/// the last segment selects nothing, for content outside the group.
#[derive(Clone, Copy)]
pub struct SegmentSelection {
    pub index: usize,
    pub enabled: bool,
}

/// A single-selection group. Tab enters the group, Left and Right select
/// adjacent choices, and Space or Return activates the selected choice.
pub fn segmented_control(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    segments: &[Segment],
    selection: SegmentSelection,
    size: SegmentSize,
    p: Palette,
    change: impl Fn(usize, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let len = segments.len();
    let selected = selection.index.min(len);
    let enabled = selection.enabled && len > 0;
    let fill = p.card.blend(p.foreground.opacity(0.08));
    let large = matches!(size, SegmentSize::Large);
    let mut group = surface(p)
        .id(id)
        .role(Role::RadioGroup)
        .aria_label(title)
        .aria_orientation(gpui::Orientation::Horizontal)
        .border_color(p.foreground.opacity(0.))
        .bg(fill)
        .h(px(if large { 28. } else { 24. }))
        .p(px(1.))
        .rounded(px(if large { 9. } else { 7. }));
    if enabled {
        let press = change.clone();
        let arrow = change.clone();
        group = focus_ring(group.focusable().tab_stop(true), p.accent)
            .aria_keyshortcuts("Left Right Space Enter")
            .on_action(move |_: &Press, _, cx| {
                cx.stop_propagation();
                press(selected.min(len - 1), cx);
            })
            .on_key_down(move |event, _, cx| {
                if event.keystroke.modifiers != gpui::Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "left" => selected.saturating_sub(1),
                    "right" => (selected + 1).min(len - 1),
                    _ => return,
                };
                cx.stop_propagation();
                if next != selected {
                    arrow(next, cx);
                }
            });
    }

    for (index, segment) in segments.iter().enumerate() {
        let on = index == selected;
        let name = match &segment.note {
            Some(note) => format!("{}. {note}", segment.title).into(),
            None => segment.title.clone(),
        };
        let background = if on { p.card } else { fill };
        let choose = change.clone();
        let mut view = surface(p)
            .id(index)
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_toggled(toggled(on))
            .aria_selected(on)
            .h_full()
            .gap_1()
            .px(px(if large { 11. } else { 10. }))
            .rounded(px(if large { 7. } else { 5. }))
            .border_color(p.foreground.opacity(0.))
            .bg(background)
            .text_size(px(13.))
            .when(on, |view| view.font_weight(FontWeight::MEDIUM))
            .when(on && enabled, |view| view.aria_active_descendant())
            .child(segment.title.clone());
        if let Some(count) = segment.count {
            let count = format!("{count}{}", if segment.more { "+" } else { "" });
            view = view.aria_value(count.clone()).child(badge(
                "count",
                segment.title.clone(),
                count,
                p,
            ));
        }
        if segment.note.is_some() {
            view = view.child(div().flex_none().size(px(6.)).rounded_full().bg(p.accent));
        }
        group = group.child(Availability::new(
            tooltip(
                activate(view, enabled, false, background, p, move |_, cx| {
                    choose(index, cx);
                }),
                name,
                p,
            ),
            enabled,
        ));
    }
    Availability::new(group, enabled)
}

fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}
