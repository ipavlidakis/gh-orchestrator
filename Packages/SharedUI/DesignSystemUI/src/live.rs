//! Text that a screen reader reads out when it appears or changes, without focus.
//!
//! The platform adapters compare the name of the node with the one of the last frame, so a line that
//! stays is read once. Its id must say what the line is about, not where it is in a list, or a line
//! that moves is read again. Text that counts, such as "5s ago", does not belong here.
//!
//! The node is an absolute child that draws nothing and lies over its line, so the layout of the
//! line stays as it is.

use accesskit::{Live, Node, Role};
use gpui::{
    App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    Position, SharedString, Style, Window, prelude::*, px, relative, size,
};

/// Announces `text` when the current speech ends. `line` draws it.
pub fn live_status(id: impl Into<ElementId>, text: impl Into<SharedString>, line: Div) -> Div {
    region(id, Role::Status, Some(Live::Polite), text, line)
}

/// Announces `text`, a failure, at once. `line` draws it.
pub fn live_alert(id: impl Into<ElementId>, text: impl Into<SharedString>, line: Div) -> Div {
    region(id, Role::Alert, Some(Live::Assertive), text, line)
}

/// A status that is not read out: the progress of a refresh over data that is on the screen. It
/// comes without an action of the person, so it would speak each time.
pub fn quiet_status(id: impl Into<ElementId>, text: impl Into<SharedString>, line: Div) -> Div {
    region(id, Role::Status, None, text, line)
}

fn region(
    id: impl Into<ElementId>,
    role: Role,
    live: Option<Live>,
    text: impl Into<SharedString>,
    line: Div,
) -> Div {
    line.child(Region {
        id: id.into(),
        role,
        live,
        text: text.into(),
    })
}

/// GPUI has no setter for the live property, so this element writes its own node.
struct Region {
    id: ElementId,
    role: Role,
    live: Option<Live>,
    text: SharedString,
}

impl Element for Region {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(self.role)
    }

    fn write_a11y_info(&self, node: &mut Node) {
        node.set_label(self.text.to_string());
        if let Some(live) = self.live {
            node.set_live(live);
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            position: Position::Absolute,
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, TestAppContext, div};

    struct Lines(&'static str);

    impl Render for Lines {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(live_status("progress", "Loading checks…", div()))
                .child(live_alert("failure", self.0, div().child(self.0)))
        }
    }

    /// The platform reads the live value and the name from these nodes.
    #[test]
    fn a_region_says_how_urgent_its_text_is() {
        for (role, live) in [
            (Role::Status, Some(Live::Polite)),
            (Role::Alert, Some(Live::Assertive)),
            (Role::Status, None),
        ] {
            let region = Region {
                id: "line".into(),
                role,
                live,
                text: "Refused".into(),
            };
            assert_eq!(region.a11y_role(), Some(role));
            let mut node = Node::new(role);
            region.write_a11y_info(&mut node);
            assert_eq!(node.live(), live);
            assert_eq!(node.label(), Some("Refused"));
        }
    }

    /// A line keeps its node while its text changes, so the change is what gets read.
    #[gpui::test]
    fn the_tree_holds_each_line_under_one_node(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, _| Lines("Offline"));
        cx.simulate_accessibility_activation();
        let tree = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            cx.update(|window, _| window.debug_a11y_tree_json().unwrap())
        };
        let node = |tree: &str, text: &str| {
            let tree: serde_json::Value = serde_json::from_str(tree).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .find(|node| node["aria"]["label"] == text)
                .map(|node| {
                    (
                        node["accesskit_id"].as_str().unwrap().to_owned(),
                        node["aria"]["role"].as_str().unwrap().to_owned(),
                    )
                })
                .unwrap()
        };
        let before = tree(cx);
        assert_eq!(node(&before, "Loading checks…").1, "Status");
        let failure = node(&before, "Offline");
        assert_eq!(failure.1, "Alert");
        view.update(cx, |view, cx| {
            view.0 = "Refused";
            cx.notify();
        });
        assert_eq!(node(&tree(cx), "Refused"), failure);
    }
}
