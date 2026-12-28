//! The element of the code. It describes the visible lines to assistive technology.
use super::{Body, HEADER, NativeDiff};
use gpui::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, Pixels, Role, SharedString, Style, Window, accesskit, relative,
    size,
};
use pull_request_feature_core::native_diff::{LINE_HEIGHT, Layout, Row, RowKind};

impl NativeDiff {
    /// The visible lines as text. VoiceOver reads nothing from drawn text by itself.
    fn describe(&self, bounds: Bounds<Pixels>, scale: f64) -> Rows {
        let height = f64::from(bounds.size.height);
        let mut lines = Rows::new();
        for (index, body, lines_in) in self.visible_parts(0., height) {
            let file = &self.files[index];
            let Body::Diff(diff, layout) = &file.body else {
                continue;
            };
            let columns = self.columns(diff, layout);
            let (top, bottom) = (lines_in.start.max((HEADER - body) as f32), lines_in.end);
            for band in &layout.bands[layout.bands_in(top, bottom)] {
                for line in Layout::lines_in(band, top, bottom) {
                    let y = f64::from(bounds.origin.y) + body + f64::from(layout.top(line));
                    for (column, row) in layout.cells(line).into_iter().enumerate() {
                        let Some(row) = row else { continue };
                        let x = f64::from(f32::from(bounds.origin.x) + columns.x(column));
                        let mut node = accesskit::Node::new(Role::Label);
                        let number = layout.address(diff, line, column);
                        let number = number.map_or(0, |(_, number)| number);
                        node.set_value(spoken(diff.rows[row], number, diff.line(diff.rows[row])));
                        node.set_bounds(accesskit::Rect {
                            x0: x * scale,
                            y0: y * scale,
                            x1: (x + f64::from(columns.width)) * scale,
                            y1: (y + f64::from(LINE_HEIGHT)) * scale,
                        });
                        lines.push(((file.path.clone(), line * 2 + column), node));
                    }
                }
            }
        }
        lines
    }
}

/// The identity and the description of each visible line.
type Rows = Vec<((SharedString, usize), accesskit::Node)>;

fn spoken(row: Row, number: u32, text: &str) -> String {
    match row.kind {
        RowKind::Context => format!("{number}: {text}"),
        RowKind::Addition => format!("Added, {number}: {text}"),
        RowKind::Deletion => format!("Deleted, {number}: {text}"),
        RowKind::NoNewline => text.trim().to_owned(),
    }
}

/// The element that draws the code. A canvas cannot add nodes to the accessibility tree.
pub(super) struct Code(pub Entity<NativeDiff>);

impl Element for Code {
    type RequestLayoutState = ();
    type PrepaintState = (Rows, Hitbox);

    fn id(&self) -> Option<ElementId> {
        Some("native-diff-code".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Document)
    }

    fn a11y_synthetic_children(
        &mut self,
        (lines, _): &mut (Rows, Hitbox),
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        for (key, node) in lines.drain(..) {
            builder.push_child(builder.synthetic_node_id(key), node);
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Rows, Hitbox) {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let lines = if window.is_a11y_active() {
            let scale = f64::from(window.scale_factor());
            self.0.read(cx).describe(bounds, scale)
        } else {
            Rows::new()
        };
        (lines, hitbox)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (_, hitbox): &mut (Rows, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |view, cx| view.paint(bounds, window, cx));
        super::pointer::listen(&self.0, hitbox, window, cx);
    }
}
