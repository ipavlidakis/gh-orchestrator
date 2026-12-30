//! Text that a screen reader reads out when it appears or changes, without focus.
//!
//! The platform adapters compare the name of the node with the one of the last frame, so a line that
//! stays is read once. Its id must say what the line is about, not where it is in a list, or a line
//! that moves is read again. Text that counts, such as "5s ago", does not belong here.

use accesskit::{Live, Node, Role};
use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, SharedString, Window, div, prelude::*,
};

/// Announces `text` when the current speech ends. `line` draws it.
pub fn live_status(id: impl Into<ElementId>, text: impl Into<SharedString>, line: Div) -> Div {
    live(id.into(), Role::Status, Live::Polite, text.into(), line)
}

/// Announces `text`, a failure, at once. `line` draws it.
pub fn live_alert(id: impl Into<ElementId>, text: impl Into<SharedString>, line: Div) -> Div {
    live(id.into(), Role::Alert, Live::Assertive, text.into(), line)
}

fn live(id: ElementId, role: Role, live: Live, text: SharedString, line: Div) -> Div {
    div().child(Region {
        id,
        role,
        live,
        text,
        child: line.into_any_element(),
    })
}

/// GPUI has no setter for the live property, so this element writes its own node.
struct Region {
    id: ElementId,
    role: Role,
    live: Live,
    text: SharedString,
    child: AnyElement,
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
        node.set_live(self.live);
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Render, TestAppContext};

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
        for (region, role, live) in [
            (live_region(Role::Status), Role::Status, Live::Polite),
            (live_region(Role::Alert), Role::Alert, Live::Assertive),
        ] {
            assert_eq!(region.a11y_role(), Some(role));
            let mut node = Node::new(role);
            region.write_a11y_info(&mut node);
            assert_eq!(node.live(), Some(live));
            assert_eq!(node.label(), Some("Refused"));
        }
    }

    fn live_region(role: Role) -> Region {
        Region {
            id: "line".into(),
            role,
            live: if role == Role::Alert {
                Live::Assertive
            } else {
                Live::Polite
            },
            text: "Refused".into(),
            child: div().into_any_element(),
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
