//! The merge methods of the status card, in the menu of the system.

use super::{METHOD, METHODS};
use crate::view::conversation_native::ConversationView;
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use gpui::{App, Context, Window};

impl ConversationView {
    /// Enter and Space on a link. Only the menu needs the window.
    pub(in crate::view) fn follow_key(
        &mut self,
        card: usize,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match url {
            METHODS => self.open_methods(card, window, cx),
            url => self.follow(card, url, cx),
        }
    }

    pub(super) fn open_methods(
        &mut self,
        card: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parts) = self.bodies.get(card).and_then(|body| body.head.as_ref()) else {
            return;
        };
        let action = &parts.head.status["action"];
        // Another change holds the method until GitHub settles it.
        let Some(status) = parts.status.as_ref().filter(|_| action["idle"] == true) else {
            return;
        };
        let titles = action["methods"].as_array().into_iter().flatten();
        let entries = titles
            .filter_map(|title| title.as_str())
            .map(|title| {
                MenuEntry::Item(MenuItem {
                    id: title.into(),
                    title: title.into(),
                    checked: action["method"] == title,
                    enabled: true,
                    shortcut: None,
                })
            })
            .collect();
        let model = Menu {
            title: "Merge method".into(),
            entries,
        };
        let open = self.open.clone();
        let complete = move |choice: Option<String>, cx: &mut App| {
            if let Some(title) = choice {
                open(&format!("{METHOD}{title}"), cx);
            }
        };
        (self.menu)(&model, status.anchor.get(), window, Box::new(complete), cx);
    }
}
