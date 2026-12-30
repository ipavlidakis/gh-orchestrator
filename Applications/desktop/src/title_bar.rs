//! The window frame for a desktop that draws none, such as GNOME on Wayland.
//! With a title bar from the system, the content stays as it is.

use gh_design_system::{BackTab, Tab};
use gh_design_system::{Palette, column, control, label, menu_is_open, row};
use gpui::{
    AnyElement, AnyWindowHandle, App, CursorStyle, Decorations, Div, MouseButton, ResizeEdge,
    SharedString, Tiling, Window, deferred, div, prelude::*, px,
};

gpui::actions!(gh_window, [CloseWindow]);

const HEIGHT: f32 = 36.;
/// The width of the area at each side that resizes the window.
const EDGE: f32 = 6.;
const CORNER: f32 = 14.;

/// The root of every window: Ctrl+W on each system, and a title bar where the
/// system draws none. `quits` says that closing this window ends the app.
pub fn frame(
    content: AnyElement,
    title: SharedString,
    quits: bool,
    window: &mut Window,
) -> AnyElement {
    let handle = window.window_handle();
    let page = match window.window_decorations() {
        Decorations::Client { tiling } => with_bar(content, title, quits, tiling, window),
        Decorations::Server => content,
    };
    div()
        .size_full()
        .on_action(move |_: &CloseWindow, window, cx| {
            // An open menu has the keys.
            if !menu_is_open(window, cx) {
                close(handle, quits, cx);
            }
        })
        .child(page)
        .into_any_element()
}

fn with_bar(
    content: AnyElement,
    title: SharedString,
    quits: bool,
    tiling: Tiling,
    window: &mut Window,
) -> AnyElement {
    let p = Palette::for_window(window.appearance(), true);
    let controls = window.window_controls();
    let maximizes = controls.maximize && window.is_resizable();
    let minimizes = controls.minimize && window.is_minimizable();
    let handle = window.window_handle();

    let buttons = row()
        .gap_1()
        // A press on a button must not start a window move.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(minimizes, |buttons| {
            buttons.child(
                control("window-minimize", "–", p, move |cx| {
                    handle
                        .update(cx, |_, window, _| window.minimize_window())
                        .ok();
                })
                .aria_label("Minimize")
                .w(px(28.)),
            )
        })
        .child(
            control("window-close", "✕", p, move |cx| close(handle, quits, cx))
                .aria_label("Close")
                .w(px(28.)),
        );
    let bar = row()
        .id("window-title-bar")
        .flex_none()
        .w_full()
        .h(px(HEIGHT))
        .px_2()
        .justify_between()
        .border_b_1()
        .border_color(p.border)
        .on_mouse_down(MouseButton::Left, move |event, window, _| {
            if event.click_count == 2 && maximizes {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, move |event, window, _| {
            if controls.window_menu {
                window.show_window_menu(event.position);
            }
        })
        .child(label(title, 12.5, p.foreground).truncate())
        // Painted after the resize areas, so that all of each button is a button.
        .child(deferred(buttons.occlude()));

    let mut frame = column()
        .id("window-frame")
        .relative()
        .size_full()
        .gap_0()
        .bg(p.background)
        .text_color(p.foreground)
        // The content binds these for itself. These are for the focus in the title bar.
        .on_action(|_: &Tab, window, cx| window.focus_next(cx))
        .on_action(|_: &BackTab, window, cx| window.focus_prev(cx))
        .child(bar)
        .child(div().flex_1().min_h_0().child(content));
    for edge in resize_edges(window.is_resizable(), tiling) {
        frame = frame.child(handle_for(edge));
    }
    frame.into_any_element()
}

/// Closing the dashboard ends the app, as the close button of the system does.
fn close(window: AnyWindowHandle, quits: bool, cx: &mut App) {
    if quits {
        cx.quit();
    } else {
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .ok();
        });
    }
}

/// The edges and corners that can resize. A tiled side stays where it is.
fn resize_edges(resizable: bool, tiling: Tiling) -> Vec<ResizeEdge> {
    use ResizeEdge::*;
    if !resizable {
        return Vec::new();
    }
    let (top, bottom) = (!tiling.top, !tiling.bottom);
    let (left, right) = (!tiling.left, !tiling.right);
    // Corners come last, so that they are above the sides.
    [
        (Top, top),
        (Bottom, bottom),
        (Left, left),
        (Right, right),
        (TopLeft, top && left),
        (TopRight, top && right),
        (BottomLeft, bottom && left),
        (BottomRight, bottom && right),
    ]
    .into_iter()
    .filter_map(|(edge, free)| free.then_some(edge))
    .collect()
}

fn handle_for(edge: ResizeEdge) -> Div {
    use ResizeEdge::*;
    let area = div().absolute().occlude();
    let side = px(EDGE);
    let corner = px(CORNER);
    match edge {
        Top => area.top_0().left_0().right_0().h(side),
        Bottom => area.bottom_0().left_0().right_0().h(side),
        Left => area.left_0().top_0().bottom_0().w(side),
        Right => area.right_0().top_0().bottom_0().w(side),
        TopLeft => area.top_0().left_0().size(corner),
        TopRight => area.top_0().right_0().size(corner),
        BottomLeft => area.bottom_0().left_0().size(corner),
        BottomRight => area.bottom_0().right_0().size(corner),
    }
    .cursor(match edge {
        Top | Bottom => CursorStyle::ResizeUpDown,
        Left | Right => CursorStyle::ResizeLeftRight,
        TopLeft | BottomRight => CursorStyle::ResizeUpLeftDownRight,
        TopRight | BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    })
    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
        cx.stop_propagation();
        window.start_window_resize(edge);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ResizeEdge::*;

    #[test]
    fn only_free_sides_of_a_resizable_window_resize() {
        assert!(resize_edges(false, Tiling::default()).is_empty());
        assert_eq!(resize_edges(true, Tiling::default()).len(), 8);
        let tiled_left = Tiling {
            left: true,
            ..Tiling::default()
        };
        assert!(resize_edges(true, tiled_left) == [Top, Bottom, Right, TopRight, BottomRight]);
    }
}
