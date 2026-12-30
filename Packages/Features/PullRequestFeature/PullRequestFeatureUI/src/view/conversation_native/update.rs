//! New content for an open view, and where a link may lead. State is kept by
//! the stable id of a comment and a revision of its content, never by position
//! alone.

use super::head;
use super::{
    BROWSER, ConversationView, Source, model::Body, model::row, model::row::CARD, rows,
    select::Selection,
};
use gpui::{ClipboardItem, Context, ListOffset, Pixels, px};
use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

/// The space above a block that a fragment link scrolls to.
const REVEAL_MARGIN: f32 = 8.;

/// A comment and the content that it had.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Key {
    /// The id, and how many comments before this one have the same.
    id: (String, usize),
    revision: u64,
}

impl Key {
    /// The same card, whatever its content is now.
    fn same(&self, other: &Self) -> bool {
        self.id == other.id
    }

    pub(super) fn name(&self) -> &str {
        &self.id.0
    }

    /// Whether this is the card of the comment `id`.
    fn names(&self, id: &str) -> bool {
        self.id.0 == id
    }

    pub fn all(sources: &[Source]) -> Vec<Self> {
        let mut seen = HashMap::new();
        sources
            .iter()
            .map(|source| {
                let count = seen.entry(source.id.as_str()).or_insert(0);
                *count += 1;
                Self::of(source, *count)
            })
            .collect()
    }

    fn of(source: &Source, occurrence: usize) -> Self {
        let mut hasher = DefaultHasher::new();
        (&source.author, &source.note, source.bot, &source.avatar).hash(&mut hasher);
        (&source.html, &source.markdown, source.tasks).hash(&mut hasher);
        // The status card holds JSON, which has no hash of its own.
        source
            .head
            .as_ref()
            .map(|head| format!("{head:?}"))
            .hash(&mut hasher);
        format!("{:?}", source.row).hash(&mut hasher);
        Self {
            id: (source.id.clone(), occurrence),
            revision: hasher.finish(),
        }
    }
}

/// Who a card is by, for its header.
pub(super) struct Author {
    pub id: String,
    pub name: String,
    pub note: String,
    pub bot: bool,
    pub avatar: Option<String>,
}

impl Author {
    pub fn of(source: &Source) -> Self {
        Self {
            id: source.id.clone(),
            name: source.author.clone(),
            note: source.note.clone(),
            bot: source.bot,
            avatar: source.avatar.clone(),
        }
    }
}

/// The schemes that the view opens. The parser allows no others, and the view
/// checks again where it opens one.
pub(super) fn opens(url: &str) -> bool {
    ["#", "http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
        })
}

/// `%C3%A9` in a fragment stands for the bytes of `é`.
fn percent_decode(fragment: &str) -> String {
    let mut parts = fragment.split('%');
    let mut out = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let byte = part
            .get(..2)
            .filter(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match byte {
            Some(byte) => out.push(byte),
            None => out.push(b'%'),
        }
        out.extend(&part.as_bytes()[if byte.is_some() { 2 } else { 0 }..]);
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl ConversationView {
    /// `set_sources` below the activity filter. The first filter keeps the reading
    /// place, and "View all activity" returns to it, as on the page.
    pub fn show(&mut self, sources: &[Source], filtered: bool, cx: &mut Context<Self>) {
        if filtered && !self.filtered {
            let top = self.list.logical_scroll_top();
            let card = (0..self.keys.len()).find(|&card| self.rows(card).contains(&top.item_ix));
            self.unfiltered = card.map(|card| {
                let row = top.item_ix - self.rows(card).start;
                (self.keys[card].clone(), row, top.offset_in_item)
            });
        }
        let cleared = self.filtered && !filtered;
        self.filtered = filtered;
        self.set_sources(sources, cx);
        let place = cleared.then(|| self.unfiltered.take()).flatten();
        if let Some((key, row, offset_in_item)) = place
            && let Some(card) = self.keys.iter().position(|shown| shown.same(&key))
        {
            let rows = self.rows(card);
            self.list.scroll_to(ListOffset {
                item_ix: (rows.start + row).min(rows.end.saturating_sub(1)),
                offset_in_item,
            });
        }
    }

    /// Shows a refreshed conversation. A comment that did not change keeps its
    /// open `details`, its Tab position and its selection.
    pub fn set_sources(&mut self, sources: &[Source], cx: &mut Context<Self>) {
        let keys = Key::all(sources);
        let same = |(a, b): &(&Key, &Key)| a == b;
        let first = self.keys.iter().zip(&keys).take_while(same).count();
        let last = self.keys[first..]
            .iter()
            .rev()
            .zip(keys[first..].iter().rev())
            .take_while(same)
            .count();
        let new_index: HashMap<_, usize> = keys
            .iter()
            .enumerate()
            .map(|(index, key)| (&key.id, index))
            .collect();
        // Where each old card is now, if its content is the same.
        let moved: Vec<Option<usize>> = self
            .keys
            .iter()
            .map(|old| {
                let at = *new_index.get(&old.id)?;
                (keys[at] == *old).then_some(at)
            })
            .collect();
        let moved_to = |card: usize| moved.get(card).copied().flatten();
        self.selection = self.selection.take().and_then(|selection| {
            let range = selection.range();
            let start = moved_to(range.start.card)?;
            // Every card between the ends stays, in the same order.
            let whole = (range.start.card..=range.end.card)
                .enumerate()
                .all(|(step, card)| moved_to(card) == Some(start + step));
            whole.then(|| {
                let shift = |mut pos: super::select::Pos| {
                    pos.card = pos.card - range.start.card + start;
                    pos
                };
                Selection {
                    anchor: shift(selection.anchor.start)..shift(selection.anchor.end),
                    head: shift(selection.head),
                }
            })
        });
        // The task that has the keyboard, to find it again in a changed body.
        let task = self.keyboard.and_then(|(card, text, link)| {
            let (number, _) = *self.bodies.get(card)?.tasks.get(&text)?;
            Some((card, number, link))
        });
        self.keyboard = self
            .keyboard
            .and_then(|(card, text, link)| Some((moved_to(card)?, text, link)));
        // A card stays open or closed when its content changes.
        let same_card = |card: usize| new_index.get(&self.keys.get(card)?.id).copied();
        let toggled: HashSet<_> = self
            .toggled
            .iter()
            .filter_map(|&(card, details)| {
                let at = if details == CARD {
                    same_card(card)
                } else {
                    moved_to(card)
                };
                Some((at?, details))
            })
            .collect();
        self.toggled = toggled;

        let top = self.list.logical_scroll_top();
        let at_top = top.item_ix == 0 && top.offset_in_item == px(0.);
        // The rows of the cards between the unchanged ends.
        let replaced = self.rows(first).start..self.rows(self.keys.len() - last).start;
        let mut kept: HashMap<_, (u64, Body)> = self
            .keys
            .iter()
            .zip(std::mem::take(&mut self.bodies))
            .map(|(key, body)| (&key.id, (key.revision, body)))
            .collect();
        self.bodies = sources
            .iter()
            .zip(&keys)
            .map(|(source, key)| match kept.remove(&key.id) {
                Some((revision, body)) if revision == key.revision => body,
                _ => Body::new(source),
            })
            .collect();
        drop(kept);
        for (body, source) in self.bodies.iter_mut().zip(sources) {
            body.pending = source.pending;
        }
        if let (None, Some((card, number, link))) = (self.keyboard, task) {
            self.keyboard = same_card(card).and_then(|card| {
                let mut tasks = self.bodies[card].tasks.iter();
                let (&text, _) = tasks.find(|(_, task)| task.0 == number)?;
                Some((card, text, link))
            });
        }
        let added = self.bodies[first..keys.len() - last]
            .iter()
            .map(rows::count)
            .sum();
        self.list.splice(replaced, added);
        self.estimate_heights();
        // The list moves its position past rows that are added before it. A reader at
        // the start, also of an empty view, stays at the start.
        if at_top {
            self.list.scroll_to(ListOffset::default());
        }
        self.keys = keys;
        self.arrange();
        self.authors = sources.iter().map(Author::of).collect();
        self.registry.borrow_mut().clear();
        self.pointer.reset();
        self.reveal = None;
        cx.notify();
    }

    /// Opens a link, or scrolls to its target in the same body.
    pub(super) fn follow(&mut self, card: usize, url: &str, cx: &mut Context<Self>) {
        // Only the header has these. A comment cannot write the clipboard.
        if self
            .bodies
            .get(card)
            .is_some_and(|body| body.head.is_some())
        {
            if let Some(name) = url.strip_prefix(head::COPY) {
                cx.write_to_clipboard(ClipboardItem::new_string(name.to_owned()));
                return;
            }
            if url.starts_with(head::SECTION)
                || url.starts_with(head::ACTION)
                || url == head::RENAME
            {
                let (open, url) = (self.open.clone(), url.to_owned());
                cx.defer(move |cx| open(&url, cx));
                return;
            }
            // The links of the header lead to GitHub.
            if opens(url) && !url.starts_with('#') {
                self.open_outside(url, cx);
                return;
            }
        }
        // Only a row that this view built has these.
        if self
            .bodies
            .get(card)
            .is_some_and(|body| body.actions.contains(url))
        {
            if let Some(value) = url.strip_prefix(head::COPY) {
                cx.write_to_clipboard(ClipboardItem::new_string(value.to_owned()));
            } else if url.starts_with(row::THREAD) || url.starts_with(row::REPLIES) {
                let (open, url) = (self.open.clone(), url.to_owned());
                cx.defer(move |cx| open(&url, cx));
            } else if opens(url) {
                // The permalink of a comment: it is already here.
                self.open_outside(url, cx);
            }
            return;
        }
        if !opens(url) {
            return;
        }
        if let Some(fragment) = url.strip_prefix('#') {
            let Some(body) = self.bodies.get(card) else {
                return;
            };
            // GitHub prefixes the ids that it writes.
            let fragment = percent_decode(fragment);
            let Some((_, text)) = body.anchors.iter().find(|(id, _)| {
                *id == fragment || id.strip_prefix("user-content-") == Some(&fragment)
            }) else {
                return;
            };
            let text = (*text).min(body.texts.len().saturating_sub(1));
            let within = body.texts.get(text).map(|text| text.within.clone());
            for details in within.unwrap_or_default() {
                if !self.shown(card, &[details]) {
                    self.toggle(card, details, cx);
                }
            }
            // The card is drawn first. The next frame knows where the block is.
            self.scroll_to_text(card, text, 0);
            cx.notify();
            return;
        }
        let (open, url) = (self.open.clone(), url.to_owned());
        cx.defer(move |cx| open(&url, cx));
    }

    fn open_outside(&self, url: &str, cx: &mut Context<Self>) {
        let (open, url) = (self.open.clone(), format!("{BROWSER}{url}"));
        cx.defer(move |cx| open(&url, cx));
    }

    /// Opens the card of a comment and the cards above it, then scrolls to it.
    /// `navigation` counts the requests, so that each one scrolls once.
    pub(in super::super) fn reveal_comment(
        &mut self,
        navigation: u64,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        if navigation == self.revealed {
            return;
        }
        // A reply that is not loaded yet is asked for again at the next frame.
        let Some(card) = self.keys.iter().position(|key| key.names(id)) else {
            return;
        };
        self.revealed = navigation;
        let mut next = Some(card);
        while let Some(at) = next {
            if !self.card_open(at) {
                self.toggle(at, CARD, cx);
            }
            let parent = self.bodies[at].row.as_ref();
            next = parent
                .and_then(|parts| parts.row.parent.as_deref())
                .and_then(|parent| self.keys.iter().position(|key| key.names(parent)));
        }
        self.scroll_to_text(card, 0, 0);
        cx.notify();
    }

    /// Scrolls the row of a text into view, then the byte to the top of it.
    pub(super) fn scroll_to_text(&mut self, card: usize, text: usize, byte: usize) {
        self.list.scroll_to(ListOffset {
            item_ix: self.row_of(card, text),
            offset_in_item: px(0.),
        });
        self.reveal = Some((card, text, byte));
    }

    /// Moves the target to the top, when its card is drawn.
    pub(super) fn show_target(&mut self, top: Pixels, cx: &mut Context<Self>) {
        if self.reveal.take().is_some() {
            let distance = top - self.list.viewport_bounds().top() - px(REVEAL_MARGIN);
            self.list.scroll_by(distance);
            cx.notify();
        }
    }

    /// Linux and FreeBSD keep a finished selection for a middle click.
    pub(super) fn write_primary(&self, cx: &mut gpui::App) {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(text) = self.selected_text() {
            cx.write_to_primary(ClipboardItem::new_string(text));
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let _: (&gpui::App, Option<ClipboardItem>) = (cx, None);
    }
}
