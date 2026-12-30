//! One wrapping text: GPUI's `StyledText`, its layout for hit tests, and its
//! links for assistive technology.

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels, Role,
    StyledText, TextLayout, TextRun, Window, accesskit,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub(super) struct Placed {
    pub card: usize,
    pub text: usize,
    pub layout: TextLayout,
    /// The part of the window that shows it.
    pub mask: Bounds<Pixels>,
}

/// The texts that the last frame drew.
pub(super) type Registry = Rc<RefCell<Vec<Placed>>>;

type Press = Rc<dyn Fn(usize, &mut App)>;

pub(super) struct Selectable {
    pub card: usize,
    pub text: usize,
    pub inner: StyledText,
    pub plain: String,
    pub links: Vec<Range<usize>>,
    pub heading: Option<u8>,
    pub registry: Registry,
    /// Follows a link for assistive technology.
    pub press: Option<Press>,
    /// The nodes of the links in this frame.
    nodes: Vec<accesskit::NodeId>,
}

impl Selectable {
    pub fn new(
        card: usize,
        text: usize,
        plain: &str,
        runs: Vec<TextRun>,
        registry: Registry,
    ) -> Self {
        // `StyledText` needs text to measure a line.
        let shown = if plain.is_empty() { " " } else { plain };
        let inner = StyledText::new(shown.to_owned());
        Self {
            card,
            text,
            inner: if plain.is_empty() {
                inner
            } else {
                inner.with_runs(runs)
            },
            plain: plain.to_owned(),
            links: Vec::new(),
            heading: None,
            registry,
            press: None,
            nodes: Vec::new(),
        }
    }
}

impl Element for Selectable {
    type RequestLayoutState = ();
    /// The bounds of each link, in window points, and the display scale.
    type PrepaintState = (Vec<Bounds<Pixels>>, f32);

    fn id(&self) -> Option<ElementId> {
        Some(("conversation-text", self.card << 20 | self.text).into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<accesskit::Role> {
        Some(match self.heading {
            Some(_) => Role::Heading,
            None => Role::Label,
        })
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        match self.heading {
            Some(level) => {
                node.set_level(usize::from(level));
                node.set_label(self.plain.clone());
            }
            None => node.set_value(self.plain.clone()),
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        (bounds, scale): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        for (index, (range, bounds)) in self.links.iter().zip(bounds).enumerate() {
            let mut node = accesskit::Node::new(Role::Link);
            node.set_label(self.plain[range.clone()].to_owned());
            node.set_bounds(accesskit::Rect {
                x0: f64::from(f32::from(bounds.left()) * *scale),
                y0: f64::from(f32::from(bounds.top()) * *scale),
                x1: f64::from(f32::from(bounds.right()) * *scale),
                y1: f64::from(f32::from(bounds.bottom()) * *scale),
            });
            node.add_action(accesskit::Action::Click);
            let id = builder.synthetic_node_id(index);
            self.nodes.push(id);
            builder.push_child(id, node);
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let (layout, _) = self.inner.request_layout(None, inspector, window, cx);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(None, inspector, bounds, &mut (), window, cx);
        let layout = self.inner.layout().clone();
        let links = self
            .links
            .iter()
            .map(|range| {
                // A link that wraps reports its first row.
                let start = layout.position_for_index(range.start).unwrap_or_default();
                let end = layout.position_for_index(range.end).unwrap_or(start);
                let right = if end.y == start.y {
                    end.x
                } else {
                    bounds.right()
                };
                Bounds::from_corners(start, gpui::point(right, start.y + layout.line_height()))
            })
            .collect();
        let mut placed = self.registry.borrow_mut();
        placed.retain(|other| (other.card, other.text) != (self.card, self.text));
        placed.push(Placed {
            card: self.card,
            text: self.text,
            layout,
            mask: window.content_mask().bounds,
        });
        (links, window.scale_factor())
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(press) = &self.press {
            for (link, node) in self.nodes.iter().enumerate() {
                let press = press.clone();
                window.on_a11y_action(*node, accesskit::Action::Click, move |_, _, cx| {
                    press(link, cx)
                });
            }
        }
        self.inner
            .paint(None, inspector, bounds, &mut (), &mut (), window, cx);
    }
}
