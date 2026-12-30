//! A proof that GPUI can draw the Conversation tree natively, with selection,
//! copy and links. The shipping Conversation does not use it yet.

mod model;
mod pointer;
mod render;
#[cfg(feature = "render-fixture")]
pub mod samples;
mod select;
mod text;

#[cfg(test)]
mod tests;

pub use model::Source;

use gh_design_system::{BackTab, Copy, Palette, Press, SelectAll, Tab};
use gpui::{
    App, ClipboardItem, Context, CursorStyle, FocusHandle, ListAlignment, ListState, MouseButton,
    Window, div, list, prelude::*, px,
};
use model::Body;
use render::{Marks, Painter};
use select::{Pos, Selection};
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use text::Registry;

pub type OpenLink = Rc<dyn Fn(&str, &mut App)>;

pub struct ConversationView {
    authors: Vec<String>,
    bodies: Vec<Body>,
    list: ListState,
    focus: FocusHandle,
    open: OpenLink,
    registry: Registry,
    selection: Option<Selection>,
    pointer: pointer::Pointer,
    /// The link that Tab is on: a card, a text and a link of that text.
    keyboard: Option<(usize, usize, usize)>,
    /// The `details` that differ from their first state.
    toggled: HashSet<(usize, usize)>,
}

impl ConversationView {
    pub fn new(sources: &[Source], open: OpenLink, cx: &mut Context<Self>) -> Self {
        Self {
            authors: sources.iter().map(|source| source.author.clone()).collect(),
            bodies: sources.iter().map(Body::new).collect(),
            list: ListState::new(sources.len(), ListAlignment::Top, px(200.)),
            focus: cx.focus_handle(),
            open,
            registry: Rc::new(RefCell::new(Vec::new())),
            selection: None,
            pointer: Default::default(),
            keyboard: None,
            toggled: HashSet::new(),
        }
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn scroll_by(&mut self, distance: f32, cx: &mut Context<Self>) {
        self.list.scroll_by(px(distance));
        cx.notify();
    }

    /// Where each link of the last frame is, for fixtures.
    pub fn link_places(&self) -> Vec<(String, f32, f32)> {
        let mut out = Vec::new();
        for placed in self.registry.borrow().iter() {
            for (range, url) in &self.bodies[placed.card].texts[placed.text].links {
                if let Some(at) = placed.layout.position_for_index(range.start) {
                    let middle = at.y + placed.layout.line_height() / 2.;
                    out.push((url.clone(), f32::from(at.x) + 4., middle.into()));
                }
            }
        }
        out
    }

    /// Where each text of the last frame starts, for fixtures.
    pub fn text_places(&self) -> Vec<(usize, String, [f32; 4])> {
        self.registry
            .borrow()
            .iter()
            .map(|placed| {
                let b = placed.layout.bounds();
                let text = &self.bodies[placed.card].texts[placed.text].text;
                let start: String = text.chars().take(30).collect();
                let rect = [b.left(), b.top(), b.size.width, b.size.height].map(f32::from);
                (placed.card, start, rect)
            })
            .collect()
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection
            .as_ref()?
            .copied(&self.bodies, |card, within| self.shown(card, within))
    }

    fn is_open(&self, card: usize, details: usize, open: bool) -> bool {
        open != self.toggled.contains(&(card, details))
    }

    /// Whether every `details` around a text is open.
    fn shown(&self, card: usize, within: &[usize]) -> bool {
        fn first_state(nodes: &[model::Node], wanted: usize) -> Option<bool> {
            use model::Node;
            nodes.iter().find_map(|node| match node {
                Node::Details {
                    id, open, content, ..
                } => (*id == wanted)
                    .then_some(*open)
                    .or_else(|| first_state(content, wanted)),
                Node::Quote(content) | Node::Alert(_, content) => first_state(content, wanted),
                Node::List(items) => items
                    .iter()
                    .find_map(|item| first_state(&item.content, wanted)),
                Node::Table { rows, .. } => rows
                    .iter()
                    .flatten()
                    .find_map(|cell| first_state(&cell.content, wanted)),
                _ => None,
            })
        }
        within.iter().all(|id| {
            first_state(&self.bodies[card].nodes, *id)
                .is_some_and(|open| self.is_open(card, *id, open))
        })
    }

    fn toggle(&mut self, card: usize, details: usize, cx: &mut Context<Self>) {
        if !self.toggled.remove(&(card, details)) {
            self.toggled.insert((card, details));
        }
        self.registry.borrow_mut().clear();
        self.list.remeasure_items(card..card + 1);
        cx.notify();
    }

    fn marks(&self, card: usize, text: usize, length: usize) -> Marks {
        Marks {
            selected: self
                .selection
                .as_ref()
                .and_then(|selection| selection.in_text(card, text, length))
                .filter(|range| !range.is_empty()),
            focused: self
                .keyboard
                .filter(|(c, t, _)| (*c, *t) == (card, text))
                .map(|(_, _, link)| self.bodies[card].texts[text].links[link].0.clone()),
        }
    }

    /// Opens a link, or scrolls to its target in the same body.
    fn follow(&mut self, card: usize, url: &str, cx: &mut Context<Self>) {
        if let Some(fragment) = url.strip_prefix('#') {
            let targets = &self.bodies[card].anchors;
            // GitHub prefixes the ids that it writes.
            if targets
                .iter()
                .any(|(id, _)| id == fragment || id.strip_prefix("user-content-") == Some(fragment))
            {
                self.list.scroll_to_reveal_item(card);
                cx.notify();
            }
            return;
        }
        let (open, url) = (self.open.clone(), url.to_owned());
        cx.defer(move |cx| open(&url, cx));
    }

    fn links(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for (card, body) in self.bodies.iter().enumerate() {
            for (index, text) in body.texts.iter().enumerate() {
                if self.shown(card, &text.within) {
                    out.extend((0..text.links.len()).map(|link| (card, index, link)));
                }
            }
        }
        out
    }

    /// Tab moves over the links. It leaves the view after the last one.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let links = self.links();
        let at = self
            .keyboard
            .and_then(|current| links.iter().position(|link| *link == current));
        let next = match (at, forward) {
            (None, true) => links.first(),
            (None, false) => links.last(),
            (Some(at), true) => links.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| links.get(at)),
        };
        self.keyboard = next.copied();
        match self.keyboard {
            Some((card, ..)) => self.list.scroll_to_reveal_item(card),
            None if forward => window.focus_next(cx),
            None => window.focus_prev(cx),
        }
        cx.notify();
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.bodies.len().checked_sub(1) else {
            return;
        };
        let text = self.bodies[card].texts.len().saturating_sub(1);
        self.selection = Some(Selection {
            anchor: Pos::default()..Pos::default(),
            head: Pos {
                card,
                text,
                byte: usize::MAX,
            },
        });
        cx.notify();
    }
}

impl gpui::Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window.appearance(), true);
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        // Each frame registers the texts that it draws.
        self.registry.borrow_mut().clear();
        let view = cx.entity();
        let cards = list(self.list.clone(), move |index, _, cx| {
            view.update(cx, |view, cx| {
                let author = view.authors[index].clone();
                let painter = Painter {
                    view,
                    card: index,
                    body: &view.bodies[index],
                    p,
                    dark,
                    cx,
                };
                render::card(painter, &author)
            })
        })
        .size_full()
        .pt_3();
        div()
            .id("conversation-native")
            .size_full()
            .bg(p.content)
            .text_color(p.foreground)
            .font_family(render::SANS)
            .cursor(if self.pointer.over_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .track_focus(&self.focus)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|view, _: &Tab, window, cx| view.step(true, window, cx)))
            .on_action(cx.listener(|view, _: &BackTab, window, cx| view.step(false, window, cx)))
            .on_action(cx.listener(|view, _: &Press, _, cx| {
                if let Some((card, text, link)) = view.keyboard {
                    let url = view.bodies[card].texts[text].links[link].1.clone();
                    view.follow(card, &url, cx);
                }
            }))
            .child(cards)
    }
}
