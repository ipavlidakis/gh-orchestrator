//! The two ways to lay out the rows: a list that scrolls and lays out only what
//! is near, or all rows at their full height inside another view that scrolls.

use super::{ConversationView, render::Painter, rows::draw};
use gh_design_system::{Palette, column};
use gpui::{AnyElement, Context, div, prelude::*, px};

fn row(
    view: &ConversationView,
    index: usize,
    p: Palette,
    dark: bool,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let Some((card, block)) = view.at_row(index) else {
        return div().into_any_element();
    };
    let painter = Painter {
        view,
        card,
        body: &view.bodies[card],
        p,
        dark,
        color: p.foreground,
        depth: 0,
        cx,
    };
    let row = draw(painter, block);
    if view.flow {
        return row;
    }
    // The page keeps its column this narrow in a wide window.
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(div().w_full().max_w(px(1000.)).min_w_0().child(row))
        .into_any_element()
}

pub(super) fn list(
    current: &ConversationView,
    p: Palette,
    dark: bool,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let view = cx.entity();
    gpui::list(current.list.clone(), move |index, _, cx| {
        view.update(cx, |view, cx| row(view, index, p, dark, cx))
    })
    .size_full()
    .pt_3()
    .into_any_element()
}

/// ponytail: lays out every loaded comment of the thread. A thread loads 20 and
/// then 50 at a time, so make this virtual only if that becomes slow.
pub(super) fn rows(
    view: &ConversationView,
    p: Palette,
    dark: bool,
    cx: &mut Context<ConversationView>,
) -> AnyElement {
    let count = view.bodies.iter().map(super::rows::count).sum();
    column()
        .w_full()
        .gap_0()
        .children((0..count).map(|index| row(view, index, p, dark, cx)))
        .into_any_element()
}
