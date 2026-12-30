//! One wrapping text: GPUI's `StyledText`, its layout for hit tests, and its
//! links for assistive technology.

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels,
    Role, StyledText, TextLayout, TextRun, Window, accesskit, fill, px,
};
use std::{cell::RefCell, collections::BTreeMap, ops::Range, rc::Rc};

pub(super) struct Placed {
    pub layout: TextLayout,
    /// The part of the window that shows it.
    pub mask: Bounds<Pixels>,
}

/// The texts that the last frame drew, by card and text.
pub(super) type Registry = Rc<RefCell<BTreeMap<(usize, usize), Placed>>>;

type Press = Rc<dyn Fn(usize, &mut App)>;
/// Takes the top of the text, in window points.
type Reveal = Rc<dyn Fn(Pixels, &mut App)>;

pub(super) struct Selectable {
    pub card: usize,
    pub text: usize,
    pub inner: StyledText,
    pub plain: String,
    pub links: Vec<Range<usize>>,
    pub heading: Option<u8>,
    /// Inline code, which has a rounded box of this colour behind it.
    pub chips: Vec<Range<usize>>,
    pub chip: Hsla,
    /// Set on the summary of a `details`.
    pub expanded: Option<bool>,
    pub registry: Registry,
    /// Follows a link for assistive technology.
    pub press: Option<Press>,
    /// The byte that the list is scrolling to.
    pub reveal: Option<(usize, Reveal)>,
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
            chips: Vec::new(),
            chip: Hsla::default(),
            expanded: None,
            registry,
            press: None,
            reveal: None,
            nodes: Vec::new(),
        }
    }
}

impl Element for Selectable {
    type RequestLayoutState = ();
    /// The bounds of each link, in window points, and the display scale.
    type PrepaintState = (Vec<Bounds<Pixels>>, f32);

    fn id(&self) -> Option<ElementId> {
        let number = super::render::key(self.card, self.text);
        Some(ElementId::NamedInteger("conversation-text".into(), number))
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
        if let Some(expanded) = self.expanded {
            // AccessKit drops the expanded state on macOS, so say it too.
            node.set_expanded(expanded);
            node.set_description(if expanded { "expanded" } else { "collapsed" });
        }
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
        (links, scale): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        let scaled = |bounds: &Bounds<Pixels>| accesskit::Rect {
            x0: f64::from(f32::from(bounds.left()) * *scale),
            y0: f64::from(f32::from(bounds.top()) * *scale),
            x1: f64::from(f32::from(bounds.right()) * *scale),
            y1: f64::from(f32::from(bounds.bottom()) * *scale),
        };
        for (index, (range, bounds)) in self.links.iter().zip(links.iter()).enumerate() {
            let mut node = accesskit::Node::new(Role::Link);
            node.set_label(self.plain[range.clone()].to_owned());
            node.set_bounds(scaled(bounds));
            node.add_action(accesskit::Action::Click);
            let id = builder.synthetic_node_id(("link", index));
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
        let around = |ranges: &[Range<usize>]| -> Vec<_> {
            ranges
                .iter()
                .map(|range| enclosing(&layout, bounds, range))
                .collect()
        };
        // Only assistive technology reads these, and each costs a scan.
        let links = if window.is_a11y_active() {
            around(&self.links)
        } else {
            Default::default()
        };
        self.registry.borrow_mut().insert(
            (self.card, self.text),
            Placed {
                layout,
                mask: window.content_mask().bounds,
            },
        );
        if let Some((byte, reveal)) = self.reveal.clone() {
            let at = self.inner.layout().position_for_index(byte);
            let top = at.map_or(bounds.top(), |at| at.y);
            cx.defer(move |cx| reveal(top, cx));
        }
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
        let layout = self.inner.layout().clone();
        for range in &self.chips {
            for part in lines(&layout, bounds, &self.plain, range) {
                window.paint_quad(fill(part, self.chip).corner_radii(px(4.)));
            }
        }
        self.inner
            .paint(None, inspector, bounds, &mut (), &mut (), window, cx);
    }
}

/// The boxes of a range, one for each line that it is on. Each is 2 points
/// wider than its text on both sides.
fn lines(
    layout: &TextLayout,
    bounds: Bounds<Pixels>,
    plain: &str,
    range: &Range<usize>,
) -> Vec<Bounds<Pixels>> {
    let height = layout.line_height();
    let mut out: Vec<(Pixels, Pixels, Pixels)> = Vec::new();
    for (at, letter) in plain[range.clone()].char_indices() {
        let at = range.start + at;
        let (Some(from), Some(to)) = (
            layout.position_for_index(at),
            layout.position_for_index(at + letter.len_utf8()),
        ) else {
            continue;
        };
        // The first letter of a wrapped line starts at its left edge.
        let left = if to.y > from.y { bounds.left() } else { from.x };
        match out.last_mut() {
            Some(line) if line.0 == to.y => line.2 = to.x,
            _ => out.push((to.y, left, to.x)),
        }
    }
    out.into_iter()
        .map(|(top, left, right)| {
            Bounds::from_corners(
                gpui::point(left - px(2.), top + px(1.)),
                gpui::point(right + px(2.), top + height - px(1.)),
            )
        })
        .collect()
}

/// The box around a range. One that wraps spans the width of its text.
fn enclosing(layout: &TextLayout, bounds: Bounds<Pixels>, range: &Range<usize>) -> Bounds<Pixels> {
    let start = layout.position_for_index(range.start).unwrap_or_default();
    let end = layout.position_for_index(range.end).unwrap_or(start);
    let (left, right) = if end.y == start.y {
        (start.x, end.x)
    } else {
        (bounds.left(), bounds.right())
    };
    Bounds::from_corners(
        gpui::point(left, start.y),
        gpui::point(right, end.y + layout.line_height()),
    )
}
