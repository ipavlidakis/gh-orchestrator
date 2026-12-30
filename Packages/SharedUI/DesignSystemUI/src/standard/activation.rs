use crate::{Palette, Press};
use gpui::{
    AccessibleAction, App, Bounds, BoxShadow, Context, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Render, Rgba, SharedString, Stateful, Window, accesskit,
    div, prelude::*, px, rgb,
};

pub(super) fn surface(p: Palette) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .text_color(p.foreground)
        .font_family(crate::family::sans())
        .line_height(px(16.))
}

pub(super) fn focus_ring(control: Stateful<Div>, accent: Rgba) -> Stateful<Div> {
    control.focus_visible(move |style| {
        style.shadow(vec![
            BoxShadow::new(px(0.), px(0.), accent.into()).spread_radius(px(2.)),
        ])
    })
}

pub(super) fn activate(
    control: Stateful<Div>,
    enabled: bool,
    keyboard_stop: bool,
    fill: Rgba,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    activate_with_outline(control, enabled, keyboard_stop, fill, p, false, action)
}

pub(super) fn activate_with_outline(
    control: Stateful<Div>,
    enabled: bool,
    keyboard_stop: bool,
    fill: Rgba,
    p: Palette,
    outline: bool,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    if !enabled {
        return control.opacity(0.45);
    }

    let mouse = action.clone();
    let accessibility = action.clone();
    let hover = if fill == p.accent {
        rgb(0xffffff).opacity(0.12)
    } else {
        p.accent.opacity(0.10)
    };
    let control = control
        .cursor_pointer()
        .hover(move |style| {
            if outline {
                style.border_color(p.secondary)
            } else {
                style.bg(interaction_fill(fill, hover))
            }
        })
        .active(move |style| {
            if outline {
                style.border_color(p.foreground)
            } else {
                style.bg(interaction_fill(fill, p.foreground.opacity(0.22)))
            }
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            mouse(window, cx);
        })
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            accessibility(window, cx);
        });

    if keyboard_stop {
        let control = control.focusable().tab_stop(true);
        // A shadow would show through a clear fill and hide the symbol.
        let control = if fill.a == 0. && !outline {
            control.focus_visible(move |style| style.border_color(p.accent))
        } else {
            focus_ring(control, p.accent)
        };
        control
            .aria_keyshortcuts("Space Enter")
            .on_action(move |_: &Press, window, cx| {
                cx.stop_propagation();
                action(window, cx);
            })
    } else {
        control
    }
}

fn interaction_fill(fill: Rgba, overlay: Rgba) -> Rgba {
    if fill.a == 0. {
        overlay
    } else {
        fill.blend(overlay)
    }
}

/// Shows `title` when the pointer rests on `control`.
pub fn tooltip(control: Stateful<Div>, title: SharedString, p: Palette) -> Stateful<Div> {
    control.tooltip(move |_, cx| {
        cx.new(|_| Tooltip {
            title: title.clone(),
            palette: p,
        })
        .into()
    })
}

struct Tooltip {
    title: SharedString,
    palette: Palette,
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // An open menu covers its button. The tooltip would lie over the menu.
        if crate::menu_is_open(window, cx) {
            return div().into_any_element();
        }
        surface(self.palette)
            .debug_selector(|| "gh-tooltip".into())
            .h(px(22.))
            .px_2()
            .rounded(px(5.))
            .shadow_sm()
            .text_size(px(11.))
            .child(self.title.clone())
            .into_any_element()
    }
}

/// GPUI's Div has no disabled-state setter. Keep its existing focus and
/// action registration and add AccessKit's actual disabled flag at the node.
pub(super) struct Availability {
    control: Stateful<Div>,
    enabled: bool,
    native_outline: Option<Box<dyn Fn(Rgba)>>,
}

impl Availability {
    pub fn new(control: Stateful<Div>, enabled: bool) -> Self {
        Self {
            control,
            enabled,
            native_outline: None,
        }
    }

    pub fn with_native_outline(mut self, outline: Box<dyn Fn(Rgba)>) -> Self {
        self.native_outline = Some(outline);
        self
    }
}

impl Element for Availability {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.control)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.control.source_location()
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        self.control.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.control.write_a11y_info(node);
        if !self.enabled {
            node.set_disabled();
        }
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.control.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.control
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(draw_outline) = &self.native_outline {
            let style =
                self.control
                    .interactivity()
                    .compute_style(id, prepaint.as_ref(), window, cx);
            let color = style
                .box_shadow
                .first()
                .map(|shadow| shadow.color)
                .or(style.border_color);
            draw_outline(color.map_or_else(Rgba::default, Rgba::from));
        }
        self.control
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}
