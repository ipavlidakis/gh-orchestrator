//! Follows the pointer in the code. The controls above the code get their own events.
use super::{Body, HEADER, NativeDiff, cards::Place, lines::Address, text::Caret};
use gpui::{
    App, Context, CursorStyle, Entity, Hitbox, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Task, Window,
};
use std::time::Duration;

/// The time between two steps of a scroll that a drag causes.
const STEP: Duration = Duration::from_millis(16);

/// A line under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hit {
    pub file: usize,
    pub line: usize,
    pub column: usize,
    /// The visual line of a wrapped line.
    pub part: usize,
    /// The horizontal position in the column.
    pub x: f32,
    pub on_number: bool,
}

/// What the pointer changes while the button is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drag {
    Lines,
    Text,
}

#[derive(Default)]
pub(super) struct Pointer {
    pub hover: Option<Hit>,
    pub drag: Option<Drag>,
    /// The last position of a drag, and the task that scrolls while it is outside the code.
    at: Point<Pixels>,
    scrolling: Option<Task<()>>,
}

impl NativeDiff {
    /// The line at a position in the window.
    fn hit(&self, position: Point<Pixels>) -> Option<Hit> {
        let position = position - self.bounds.origin;
        let y = f64::from(position.y);
        let (file, body, _) = self.visible_parts(y, y + 0.5).next()?;
        let Body::Diff(diff, layout) = &self.files[file].body else {
            return None;
        };
        let columns = self.columns(diff, layout);
        let (column, x) = columns.at(position.x.into())?;
        let y = (y - body) as f32;
        let line = layout.line_at(y)?;
        Some(Hit {
            file,
            line,
            column,
            part: layout.part_at(line, y),
            x,
            on_number: x < columns.gutter,
        })
    }

    /// The nearest line of a file, also for a position outside the file.
    fn nearest(&self, file: usize, column: Option<usize>, position: Point<Pixels>) -> Option<Hit> {
        let position = position - self.bounds.origin;
        let Body::Diff(diff, layout) = &self.files[file].body else {
            return None;
        };
        let y = f64::from(position.y) + self.scroll - self.tops[file] - HEADER;
        let y = match self.files[file].place(y) {
            Place::Line(y) => y,
            Place::Card(id, _) => {
                let slot = self.files[file].slots.iter().find(|slot| slot.id == id)?;
                f64::from(slot.at) - 1.
            }
        };
        let columns = self.columns(diff, layout);
        let x = f32::from(position.x);
        let column = column.unwrap_or(usize::from(columns.count > 1 && x >= columns.x(1)));
        let line = layout.nearest(y as f32);
        Some(Hit {
            file,
            line,
            column,
            part: layout.part_at(line, y as f32),
            x: x - columns.x(column),
            on_number: false,
        })
    }

    pub(super) fn address(&self, hit: Hit) -> Option<Address> {
        match &self.files[hit.file].body {
            Body::Diff(diff, layout) => layout.address(diff, hit.line, hit.column),
            Body::Message(_) => None,
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &Window, cx: &mut Context<Self>) {
        if self.on_comment_button(event.position) {
            return;
        }
        self.text = None;
        cx.notify();
        let Some(hit) = self.hit(event.position) else {
            return;
        };
        self.pointer.drag = match hit.on_number {
            true => self
                .press_number(hit, event.modifiers.shift)
                .then_some(Drag::Lines),
            false => {
                let caret = self.caret(hit, window);
                self.press_text(hit, caret, event.click_count, event.modifiers.shift);
                Some(Drag::Text)
            }
        };
        self.pointer.at = event.position;
    }

    fn moved(
        &mut self,
        event: &MouseMoveEvent,
        inside: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // The button can go up outside the window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.release();
        }
        if self.pointer.drag.is_some() {
            self.pointer.at = event.position;
            self.drag(window, cx);
        }
        let hit = inside.then(|| self.hit(event.position)).flatten();
        let hit = hit.filter(|hit| self.address(*hit).is_some());
        let place = |hit: Option<Hit>| {
            hit.map(|hit| Hit {
                x: 0.,
                part: 0,
                ..hit
            })
        };
        if place(hit) != place(self.pointer.hover) {
            cx.notify();
        }
        self.pointer.hover = hit;
    }

    fn release(&mut self) {
        self.pointer.drag = None;
        self.pointer.scrolling = None;
    }

    fn drag(&mut self, window: &Window, cx: &mut Context<Self>) {
        let position = self.pointer.at;
        match self.pointer.drag {
            Some(Drag::Lines) => {
                let file = self.lines.as_ref().and_then(|lines| self.file(&lines.path));
                let hit = file.and_then(|file| self.nearest(file, None, position));
                if let Some(head) = hit.and_then(|hit| self.address(hit))
                    && let Some(lines) = &mut self.lines
                {
                    lines.head = head;
                }
            }
            Some(Drag::Text) => {
                let Some(text) = &self.text else { return };
                let hit = self
                    .file(&text.path)
                    .and_then(|file| self.nearest(file, Some(text.column), position));
                let caret: Option<Caret> = hit.map(|hit| self.caret(hit, window));
                if let (Some(text), Some(caret)) = (&mut self.text, caret) {
                    text.head = caret;
                }
            }
            None => return,
        }
        cx.notify();
        let over = self.overshoot();
        if over == 0. {
            self.pointer.scrolling = None;
        } else if self.pointer.scrolling.is_none() {
            self.pointer.scrolling = Some(cx.spawn_in(window, async |view, cx| {
                loop {
                    cx.background_executor().timer(STEP).await;
                    let next = view.update_in(cx, |view, window, cx| {
                        view.scroll_to(view.scroll + view.overshoot().clamp(-60., 60.), cx);
                        view.drag(window, cx);
                    });
                    if next.is_err() {
                        return;
                    }
                }
            }));
        }
    }

    /// The distance between a drag and the visible code.
    fn overshoot(&self) -> f64 {
        let y = f64::from(self.pointer.at.y - self.bounds.origin.y);
        let end = f64::from(self.bounds.size.height);
        y.min(0.) + (y - end).max(0.)
    }
}

pub(super) fn listen(view: &Entity<NativeDiff>, hitbox: &Hitbox, window: &mut Window, cx: &App) {
    let cursor = match view.read(cx).pointer.hover {
        Some(hit) if hit.on_number => CursorStyle::PointingHand,
        Some(_) => CursorStyle::IBeam,
        None => CursorStyle::Arrow,
    };
    window.set_cursor_style(cursor, hitbox);
    let (press, moved, release) = (view.clone(), view.clone(), view.clone());
    let (over, inside) = (hitbox.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx: &mut App| {
        if phase.bubble() && event.button == MouseButton::Left && over.is_hovered(window) {
            press.update(cx, |view, cx| view.press(event, window, cx));
        }
    });
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
        if phase.bubble() {
            let inside = inside.is_hovered(window);
            moved.update(cx, |view, cx| view.moved(event, inside, window, cx));
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase.capture() {
            release.update(cx, |view, _| view.release());
        }
    });
}
