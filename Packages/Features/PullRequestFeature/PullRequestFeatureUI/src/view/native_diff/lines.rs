//! Selects lines for a comment. The numbers select, and the button beside the pointer comments.
use super::{Body, NativeDiff, headers::header_button};
use crate::commands::commands;
use gh_design_system::{Palette, tooltip, typography};
use gpui::{
    App, Context, DispatchPhase, Entity, Hitbox, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Window, black, prelude::*, px,
    white,
};
use pull_request_feature_core::{
    native_diff::{FileDiff, LINE_HEIGHT, Layout},
    review::{Selection, Side},
};
use std::ops::Range;

/// The side and the number of a line.
type Address = (Side, u32);

/// A line under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hit {
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// The horizontal position in the column.
    pub x: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selected {
    pub path: SharedString,
    /// The line that stays when the pointer moves, and the other end.
    anchor: Address,
    head: Address,
}

#[derive(Default)]
pub(super) struct Lines {
    pub selected: Option<Selected>,
    pub hover: Option<Hit>,
    dragging: bool,
}

impl Selected {
    /// The drawn lines of the selection, and the columns that it covers.
    pub fn drawn(&self, diff: &FileDiff, layout: &Layout) -> Option<(Range<usize>, [bool; 2])> {
        let ends = [self.anchor, self.head];
        let [a, b] = ends.map(|(side, number)| layout.line_of(diff, side, number));
        let (a, b) = (a?, b?);
        let columns = [Side::Left, Side::Right]
            .map(|side| !layout.is_split() || ends.iter().any(|end| end.0 == side));
        Some((a.min(b)..a.max(b) + 1, columns))
    }

    /// The selection as GitHub reads it, from the first line to the last one.
    fn selection(&self, diff: &FileDiff, layout: &Layout) -> Selection {
        let mut ends = [self.anchor, self.head];
        ends.sort_by_key(|(side, number)| {
            (layout.line_of(diff, *side, *number), *side == Side::Right)
        });
        Selection {
            path: self.path.to_string(),
            start: ends[0].1,
            end: ends[1].1,
            start_side: ends[0].0,
            end_side: ends[1].0,
        }
    }

    /// The end that is farther from a line stays when a shift-click extends the selection.
    fn extend(&mut self, diff: &FileDiff, layout: &Layout, to: Address) {
        let line = |end: Address| layout.line_of(diff, end.0, end.1).unwrap_or(0);
        if line(self.head).abs_diff(line(to)) > line(self.anchor).abs_diff(line(to)) {
            self.anchor = self.head;
        }
        self.head = to;
    }
}

impl NativeDiff {
    /// The line at a position in the window.
    pub(super) fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        let position = position - self.bounds.origin;
        let y = f64::from(position.y);
        let (file, body, _) = self.visible_parts(y, y + 0.5).next()?;
        let Body::Diff(diff, layout) = &self.files[file].body else {
            return None;
        };
        let (column, x) = self.columns(diff, layout).at(position.x.into())?;
        let line = layout.line_at((y - body) as f32)?;
        Some(Hit {
            file,
            line,
            column,
            x,
        })
    }

    fn address(&self, hit: Hit) -> Option<Address> {
        match &self.files[hit.file].body {
            Body::Diff(diff, layout) => layout.address(diff, hit.line, hit.column),
            Body::Message(_) => None,
        }
    }

    fn press(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(hit) = self.hit(event.position) else {
            return;
        };
        let (Some(address), Body::Diff(diff, layout)) =
            (self.address(hit), &self.files[hit.file].body)
        else {
            return;
        };
        let gutter = self.columns(diff, layout).gutter;
        let on_button = self.lines.hover.is_some_and(|line| line.line == hit.line)
            && self.allows_comments
            && (gutter - 12. ..gutter + 12.).contains(&hit.x);
        if hit.x >= gutter || on_button {
            return;
        }
        let path = &self.files[hit.file].path;
        let current = self.lines.selected.take().filter(|old| old.path == *path);
        self.lines.selected = match current {
            Some(mut old) if event.modifiers.shift => {
                old.extend(diff, layout, address);
                Some(old)
            }
            Some(old) if old.anchor == address && old.head == address => None,
            _ => Some(Selected {
                path: path.clone(),
                anchor: address,
                head: address,
            }),
        };
        self.lines.dragging = self.lines.selected.is_some();
        cx.notify();
    }

    fn point(&mut self, event: &MouseMoveEvent, inside: bool, cx: &mut Context<Self>) {
        let hit = inside.then(|| self.hit(event.position)).flatten();
        let hit = hit.filter(|hit| self.address(*hit).is_some());
        if self.lines.dragging
            && let Some(hit) = hit
            && let Some(head) = self.address(hit)
            && let Some(selected) = &mut self.lines.selected
            && selected.path == self.files[hit.file].path
            && selected.head != head
        {
            selected.head = head;
            cx.notify();
        }
        let line = |hit: Option<Hit>| hit.map(|hit| (hit.file, hit.line, hit.column));
        if line(hit) != line(self.lines.hover) {
            cx.notify();
        }
        self.lines.hover = hit;
    }

    /// Opens the comment sheet for the line, or for the selection that contains it.
    fn comment(&self, hit: Hit) -> Option<Selection> {
        let file = &self.files[hit.file];
        let Body::Diff(diff, layout) = &file.body else {
            return None;
        };
        let address = self.address(hit)?;
        let includes = |selected: &&Selected| {
            let one_side = selected.anchor.0 == selected.head.0;
            selected.path == file.path
                && (!one_side || selected.anchor.0 == address.0)
                && selected
                    .drawn(diff, layout)
                    .is_some_and(|(lines, _)| lines.contains(&hit.line))
        };
        let line = Selected {
            path: file.path.clone(),
            anchor: address,
            head: address,
        };
        let selected = self.lines.selected.as_ref().filter(includes);
        Some(selected.unwrap_or(&line).selection(diff, layout))
    }

    /// The button that comments on the line under the pointer. The file headers cover it.
    pub(super) fn comment_button(&self, p: Palette) -> Option<impl IntoElement + use<>> {
        let hit = self.lines.hover.filter(|_| self.allows_comments)?;
        let Body::Diff(diff, layout) = &self.files[hit.file].body else {
            return None;
        };
        let top = self.line_y(hit.file, layout.top(hit.line));
        let columns = self.columns(diff, layout);
        let (side, number) = self.address(hit)?;
        let side = match side {
            Side::Left => "old",
            Side::Right => "new",
        };
        let name = SharedString::from(format!("Add comment on {side} line {number}"));
        let (viewer, selection) = (self.viewer, self.comment(hit)?);
        let button = header_button("native-diff-comment", name.clone(), true, move |cx| {
            (commands(cx).line_comment)(viewer, selection.clone(), cx);
        })
        .size_full()
        .justify_center()
        .rounded(px(6.))
        .bg(match self.theme.dark {
            true => white().opacity(0.12),
            false => black().opacity(0.07),
        })
        .border_1()
        .border_color(p.accent.opacity(0.))
        .focus_visible(move |style| style.border_color(p.accent))
        .child(gh_design_system::label("+", typography::BODY, p.foreground));
        Some(
            gpui::div()
                .absolute()
                .left(px(columns.x(hit.column) + columns.gutter - 12.))
                .top(px(top as f32 - (24. - LINE_HEIGHT) / 2.))
                .size(px(24.))
                .child(tooltip(button, name, p)),
        )
    }

    /// The position in the view of a position in a file body without cards.
    pub(super) fn line_y(&self, file: usize, y: f32) -> f64 {
        let place = super::cards::Place::Line(f64::from(y));
        self.tops[file] + super::HEADER + self.files[file].position(&place) - self.scroll
    }
}

/// Follows the pointer in the code. The controls above the code get their own events.
pub(super) fn listen(view: &Entity<NativeDiff>, hitbox: &Hitbox, window: &mut Window) {
    let (press, point, release) = (view.clone(), view.clone(), view.clone());
    let (over, inside) = (hitbox.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Bubble
            && event.button == MouseButton::Left
            && over.is_hovered(window)
        {
            press.update(cx, |view, cx| view.press(event, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            let inside = inside.is_hovered(window);
            point.update(cx, |view, cx| view.point(event, inside, cx));
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            release.update(cx, |view, _| view.lines.dragging = false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{Left, Right};

    #[test]
    fn a_selection_goes_from_the_first_line_to_the_last_one() {
        let diff = FileDiff::parse("@@ -1,3 +1,3 @@\n a\n-b\n+B\n c").unwrap();
        let mut selected = Selected {
            path: "a".into(),
            anchor: (Right, 3),
            head: (Left, 2),
        };
        for split in [false, true] {
            let layout = Layout::new(&diff, split);
            let value = selected.selection(&diff, &layout);
            let ends = (value.start_side, value.start, value.end_side, value.end);
            assert_eq!(ends, (Left, 2, Right, 3));
        }
        let layout = Layout::new(&diff, false);
        selected.extend(&diff, &layout, (Right, 1));
        assert_eq!((selected.anchor, selected.head), ((Right, 3), (Right, 1)));
        selected.extend(&diff, &layout, (Right, 2));
        assert_eq!((selected.anchor, selected.head), ((Right, 1), (Right, 2)));
        let split = Layout::new(&diff, true);
        let drawn = selected.drawn(&diff, &split);
        assert_eq!(drawn, Some((0..2, [false, true])));
    }
}
