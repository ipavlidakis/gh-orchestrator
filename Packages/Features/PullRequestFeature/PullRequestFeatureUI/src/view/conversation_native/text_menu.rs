//! The menu of a right click on the comments: the link under the pointer, the selection,
//! and what the system can do with it.

use super::{BROWSER, ConversationView, Pos, Selection, update::opens};
use crate::commands::Commands;
use crate::host::TextServices;
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use gpui::{App, Bounds, Context, MouseDownEvent, Pixels, Point, Window, px, size};

/// The most characters of the selection that "Look Up" shows.
const TITLE: usize = 25;

impl ConversationView {
    pub(super) fn context_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let at = event.position;
        let services = cx
            .try_global::<Commands>()
            .and_then(|commands| commands.native_host.text_services);
        // A link of the page itself or of a button has no address to offer.
        let link = self.link_at(at).and_then(|place| {
            let url = self.url(place)?;
            let address = url.strip_prefix(BROWSER).unwrap_or(&url).to_owned();
            (opens(&address) && !address.starts_with('#')).then_some((place.0, url, address))
        });
        // The system looks up the word under the pointer, unless it is in the selection.
        if services.is_some() {
            self.select_under(at);
            cx.notify();
        }
        let selected = self.selected_text();
        let mut entries = Vec::new();
        let item = |id: &str, title: String, enabled| {
            MenuEntry::Item(MenuItem {
                id: id.into(),
                title,
                checked: false,
                enabled,
                shortcut: None,
            })
        };
        if link.is_some() {
            entries.push(item("open-link", "Open Link".into(), true));
            entries.push(item("copy-link", "Copy Link".into(), true));
            entries.push(MenuEntry::Separator);
        }
        if let (Some(_), Some(text)) = (services, &selected) {
            entries.push(item("look-up", format!("Look Up “{}”", short(text)), true));
            entries.push(MenuEntry::Separator);
        }
        entries.push(item("copy", "Copy".into(), selected.is_some()));
        if let Some(services) = services {
            entries.push(item("share", "Share…".into(), selected.is_some()));
            entries.push(MenuEntry::Separator);
            let speak = "Start Speaking".into();
            entries.push(item("speak", speak, selected.is_some()));
            let stop = "Stop Speaking".into();
            entries.push(item("stop", stop, (services.speaking)()));
        }
        let model = Menu {
            title: "Selection".into(),
            entries,
        };
        let view = cx.weak_entity();
        let place = [f32::from(at.x), f32::from(at.y)];
        let window_handle = window.window_handle();
        let complete = move |choice: Option<String>, cx: &mut App| {
            let Some(choice) = choice else {
                return;
            };
            match (choice.as_str(), link, selected) {
                ("open-link", Some((card, url, _)), _) => {
                    view.update(cx, |view, cx| view.follow(card, &url, cx)).ok();
                }
                ("copy-link", Some((_, _, address)), _) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(address));
                }
                ("copy", ..) => {
                    view.update(cx, |view, cx| view.write_selection(cx)).ok();
                }
                (choice, _, selected) => {
                    if let Some(services) = services {
                        let text = selected.as_deref();
                        serve(services, choice, text, place, window_handle, cx);
                    }
                }
            }
        };
        let anchor = Bounds::new(at, size(px(0.), px(0.)));
        (self.menu)(&model, anchor, window, Box::new(complete), cx);
    }

    /// Selects the word under a point that is over a text outside the selection.
    fn select_under(&mut self, at: Point<Pixels>) {
        let over = self
            .registry
            .borrow()
            .values()
            .any(|placed| placed.layout.bounds().contains(&at) && placed.mask.contains(&at));
        let Some((caret, under)) = self.caret(at).filter(|_| over) else {
            return;
        };
        let selected = self.selection.as_ref().is_some_and(|selection| {
            let range = selection.range();
            (range.start..range.end).contains(&Pos {
                byte: under,
                ..caret
            })
        });
        if selected {
            return;
        }
        let word = self.word_at(caret, under);
        let place = |byte| Pos { byte, ..caret };
        self.selection = Some(Selection {
            anchor: place(word.start)..place(word.end),
            head: place(word.end),
        });
    }
}

/// Runs a choice that the system carries out.
fn serve(
    services: TextServices,
    choice: &str,
    selected: Option<&str>,
    place: [f32; 2],
    window: gpui::AnyWindowHandle,
    cx: &mut App,
) {
    if choice == "stop" {
        return (services.stop_speaking)();
    }
    let Some(text) = selected else {
        return;
    };
    if choice == "speak" {
        return (services.speak)(text);
    }
    window
        .update(cx, |_, window, _| match choice {
            "look-up" => (services.look_up)(window, text, place),
            "share" => (services.share)(window, text, place),
            _ => {}
        })
        .ok();
}

/// The start of a selection on one line, for the title of "Look Up".
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(TITLE) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests;
