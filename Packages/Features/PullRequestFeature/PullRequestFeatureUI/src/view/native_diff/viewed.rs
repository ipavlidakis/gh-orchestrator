//! The Viewed checkbox of a file header. It has the size, the colours and the states of
//! `ViewerViewedButton`, so both views look the same.
use super::{File, headers::header_button};
use crate::commands::commands;
use gh_design_system::{Palette, icon, label, spinner, tooltip, typography};
use gpui::{
    App, BorderStyle, Bounds, Div, Element, ElementId, FontWeight, GlobalElementId,
    InspectorElementId, LayoutId, PathBuilder, Pixels, Rgba, Role, Stateful, Toggled, Window,
    accesskit, canvas, div, fill, point, prelude::*, px, quad, rgb,
};

/// The colours of `ViewerColors`.
struct Colors {
    text: Rgba,
    control: Rgba,
    border: Rgba,
    secondary: Rgba,
    accent: Rgba,
    accent_fill: Rgba,
    warning: Rgba,
}

impl Colors {
    fn new(dark: bool) -> Self {
        let pick = |light, night| rgb(if dark { night } else { light });
        Self {
            text: pick(0x000000, 0xffffff).opacity(0.85),
            control: pick(0xf7f7f8, 0x323237),
            border: pick(0xdcdbe1, 0x53525a),
            secondary: pick(0x5c5c63, 0xb4b3b8),
            accent: pick(0x0969da, 0x4c9aff),
            accent_fill: pick(0x0969da, 0x1f6feb),
            warning: pick(0x8a4a00, 0xf0a050),
        }
    }
}

pub(super) fn viewed_button(
    viewer: u64,
    index: usize,
    file: &File,
    allowed: bool,
    dark: bool,
    p: Palette,
) -> impl IntoElement + use<> {
    let c = Colors::new(dark);
    let enabled = allowed && !file.pending;
    let (name, hint) = if file.retry {
        (format!("Check viewed status for {}", file.path), "")
    } else {
        let hint = if file.pending {
            "Saving to GitHub…"
        } else if file.viewed {
            "Mark as not viewed"
        } else {
            "Mark as viewed"
        };
        (format!("Viewed, {}", file.path), hint)
    };
    let help = file.error.clone().unwrap_or(hint.into());
    let glyph = div().flex_none().size(px(14.));
    let glyph = if file.retry {
        glyph.child(icon("exclamationmark.triangle.fill", c.warning).points(17))
    } else if file.pending {
        glyph.child(div().m(px(-1.)).child(spinner(
            ("native-diff-saving", index),
            "Saving to GitHub",
            p,
        )))
    } else {
        glyph.child(checkbox(file.viewed, &c))
    };
    let path = file.path.clone();
    let button = header_button(("native-diff-viewed", index), name, enabled, move |cx| {
        let set_viewed = commands(cx).set_viewed.clone();
        set_viewed(viewer, &path, cx);
    })
    .role(Role::CheckBox)
    .aria_toggled(if file.viewed {
        Toggled::True
    } else {
        Toggled::False
    })
    .aria_description(help.clone())
    .flex_none()
    .w(px(84.))
    .h(px(28.))
    .mr(px(4.))
    // The border is inside the box, so the mark starts at 10 points.
    .pl(px(9.))
    .gap(px(6.))
    .rounded(px(6.))
    .border_1()
    .border_color(if file.viewed {
        c.accent.opacity(0.5)
    } else {
        c.border
    })
    .bg(if file.viewed {
        c.accent.opacity(0.14)
    } else {
        c.control
    })
    .when(enabled, |button| {
        button.active(move |style| style.bg(c.control.blend(c.text.opacity(0.1))))
    })
    .focus_visible(move |style| style.border_color(c.accent))
    .child(glyph)
    .child(
        label(
            "Viewed",
            typography::METADATA,
            if !allowed && !file.pending {
                c.secondary
            } else if file.viewed {
                c.accent
            } else if file.pending {
                c.secondary
            } else {
                c.text
            },
        )
        .font_weight(FontWeight::SEMIBOLD),
    );
    Described {
        control: tooltip(button, help, p),
        enabled,
    }
}

/// A 14 point box with the tick of `ViewerViewedButton`. Layout would round the box and not the
/// tick, so one canvas draws both.
fn checkbox(on: bool, c: &Colors) -> impl IntoElement + use<> {
    let (filled, outline) = (c.accent_fill, c.secondary);
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if !on {
                let line = quad(
                    bounds,
                    px(3.75),
                    outline.opacity(0.),
                    px(1.5),
                    outline,
                    BorderStyle::Solid,
                );
                window.paint_quad(line);
                return;
            }
            window.paint_quad(fill(bounds.inset(px(0.75)), filled).corner_radii(px(3.)));
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let mut tick = PathBuilder::stroke(px(1.7));
            tick.move_to(at(3.5, 7.3));
            tick.line_to(at(6., 9.8));
            tick.line_to(at(10.6, 4.6));
            if let Ok(tick) = tick.build() {
                window.paint_path(tick, rgb(0xffffff));
            }
        },
    )
    .size_full()
}

/// Tells assistive technology that a control is disabled. A `div` has no property for it.
struct Described {
    control: Stateful<Div>,
    enabled: bool,
}

impl Element for Described {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.control)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.control.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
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
        self.control
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }
}
