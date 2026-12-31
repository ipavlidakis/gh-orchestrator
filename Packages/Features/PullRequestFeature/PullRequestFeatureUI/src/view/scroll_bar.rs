//! The scroll bar of the drawn documents. The pointer can drag it, or click the track to
//! move a page. It hides while nothing moves where the system hides its scroll bars.
use gpui::{
    App, Bounds, Context, CursorStyle, Entity, Hitbox, HitboxBehavior, Hsla, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, Pixels, Role, Task, Window, canvas,
    div, fill, point, prelude::*, px, size,
};
use std::time::{Duration, Instant};

/// The strip that takes the pointer.
const STRIP: Pixels = px(12.);
const EDGE: f64 = 3.;
const SHORTEST: f64 = 28.;
const LINGER: Duration = Duration::from_millis(700);

/// A view that the bar scrolls.
pub(in crate::view) trait Scrolls: Sized + 'static {
    fn bar(&self) -> &ScrollBar;
    fn bar_mut(&mut self) -> &mut ScrollBar;
    /// The height of all the content, and how far it is scrolled.
    fn content(&self) -> (f64, f64);
    /// The distance of a click on the track, for a view of a height.
    fn page(&self, view: f64) -> f64;
    fn scroll_bar_to(&mut self, scroll: f64, cx: &mut Context<Self>);
    fn thumb_color(&self, window: &Window) -> Hsla;
    /// The pointer takes the thumb, or lets it go.
    fn drag_changed(&mut self, _dragging: bool) {}
}

#[derive(Default)]
pub(in crate::view) struct ScrollBar {
    /// The distance from the top of the thumb to the pointer that drags it.
    grab: Option<f64>,
    hovered: bool,
    moved: Option<Instant>,
    /// The position of the last frame.
    seen: f64,
    hide: Option<Task<()>>,
}

impl ScrollBar {
    /// Shows a scroll bar that the system hides while nothing moves.
    fn seen<V: 'static>(&mut self, scroll: f64, cx: &mut Context<V>) {
        if std::mem::replace(&mut self.seen, scroll) != scroll && cx.should_auto_hide_scrollbars() {
            self.moved = Some(Instant::now());
            self.hide = Some(cx.spawn(async |view, cx| {
                cx.background_executor().timer(LINGER).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            }));
        }
    }

    fn visible(&self, cx: &App) -> bool {
        !cx.should_auto_hide_scrollbars()
            || self.hovered
            || self.grab.is_some()
            || self.moved.is_some_and(|time| time.elapsed() < LINGER)
    }
}

/// The top and the height of the thumb, or nothing if the document fits the view.
fn thumb(view: f64, all: f64, scroll: f64) -> Option<(f64, f64)> {
    let track = view - EDGE * 2.;
    if all <= view || track <= SHORTEST {
        return None;
    }
    let height = (track * view / all).max(SHORTEST);
    let progress = (scroll / (all - view)).clamp(0., 1.);
    Some((EDGE + (track - height) * progress, height))
}

/// The scroll position that puts the top of the thumb at a position.
fn scroll_at(top: f64, view: f64, all: f64) -> f64 {
    let Some((_, height)) = thumb(view, all, 0.) else {
        return 0.;
    };
    let range = view - EDGE * 2. - height;
    ((top - EDGE) / range).clamp(0., 1.) * (all - view)
}

/// The bar at the right edge of its parent, which must be positioned.
pub(in crate::view) fn scroll_bar<V: Scrolls>(
    view: Entity<V>,
    id: &'static str,
    label: &'static str,
    (all, scroll): (f64, f64),
    height: f64,
) -> impl IntoElement {
    let end = (all - height).max(0.);
    div()
        .id(id)
        .role(Role::ScrollBar)
        .aria_label(label)
        .aria_orientation(Orientation::Vertical)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(end)
        .aria_numeric_value(scroll.min(end))
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(STRIP)
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, cx| {
                    view.update(cx, |this, cx| paint(this, bounds, window, cx));
                    listen(&view, bounds, hitbox, window);
                },
            )
            .size_full(),
        )
}

fn paint<V: Scrolls>(
    this: &mut V,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let (all, scroll) = this.content();
    this.bar_mut().seen(scroll, cx);
    let view = f64::from(bounds.size.height);
    let Some((top, height)) = thumb(view, all, scroll) else {
        return;
    };
    let bar = this.bar();
    if !bar.visible(cx) {
        return;
    }
    let wide = bar.hovered || bar.grab.is_some();
    let (width, opacity) = if wide { (8., 0.85) } else { (5., 0.6) };
    let thumb = Bounds::new(
        point(
            bounds.right() - px(width + 2.),
            bounds.origin.y + px(top as f32),
        ),
        size(px(width), px(height as f32)),
    );
    let color = this.thumb_color(window).opacity(opacity);
    window.paint_quad(fill(thumb, color).corner_radii(px(width / 2.)));
}

fn press<V: Scrolls>(this: &mut V, y: f64, view: f64, cx: &mut Context<V>) {
    let (all, scroll) = this.content();
    let Some((top, height)) = thumb(view, all, scroll) else {
        return;
    };
    let page = this.page(view);
    if y < top {
        this.scroll_bar_to(scroll - page, cx);
    } else if y > top + height {
        this.scroll_bar_to(scroll + page, cx);
    } else {
        this.bar_mut().grab = Some(y - top);
        this.drag_changed(true);
        cx.notify();
    }
}

fn release<V: Scrolls>(this: &mut V, cx: &mut Context<V>) {
    if this.bar_mut().grab.take().is_some() {
        this.drag_changed(false);
        cx.notify();
    }
}

fn listen<V: Scrolls>(
    view: &Entity<V>,
    bounds: Bounds<Pixels>,
    hitbox: Hitbox,
    window: &mut Window,
) {
    let height = f64::from(bounds.size.height);
    let y = move |position: gpui::Point<Pixels>| f64::from(position.y - bounds.origin.y);
    window.set_cursor_style(CursorStyle::Arrow, &hitbox);
    let (down, over) = (view.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.bubble() && event.button == MouseButton::Left && over.is_hovered(window) {
            cx.stop_propagation();
            down.update(cx, |view, cx| press(view, y(event.position), height, cx));
        }
    });
    let moved = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if !phase.capture() {
            return;
        }
        let hovered = hitbox.is_hovered(window);
        let dragged = moved.update(cx, |view, cx| {
            if view.bar().hovered != hovered {
                view.bar_mut().hovered = hovered;
                cx.notify();
            }
            // The button can go up outside the window.
            if event.pressed_button != Some(MouseButton::Left) {
                release(view, cx);
            }
            let Some(grab) = view.bar().grab else {
                return false;
            };
            let target = scroll_at(y(event.position) - grab, height, view.content().0);
            view.scroll_bar_to(target, cx);
            true
        });
        if dragged {
            cx.stop_propagation();
        }
    });
    let up = view.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase.capture() {
            up.update(cx, release);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_and_the_scroll_position_agree() {
        assert_eq!(thumb(800., 800., 0.), None);
        for all in [900., 20_000., 1_000_000.] {
            for part in [0., 0.25, 1.] {
                let scroll = (all - 800.) * part;
                let (top, height) = thumb(800., all, scroll).unwrap();
                assert!(top >= EDGE && top + height <= 800. - EDGE + 1e-9);
                assert!((scroll_at(top, 800., all) - scroll).abs() < 1e-6);
            }
        }
        assert_eq!(scroll_at(-50., 800., 900.), 0.);
        assert_eq!(scroll_at(5_000., 800., 900.), 100.);
    }
}
