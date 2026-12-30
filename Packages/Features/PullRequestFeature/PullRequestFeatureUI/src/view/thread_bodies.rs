//! The comments of a review thread, drawn with the Markdown view of the Conversation.

use super::conversation_native::{ConversationView, Source};
use crate::commands::commands;
use gpui::{App, AppContext, Entity};
use std::{collections::BTreeMap, rc::Rc};

/// One view for each thread that has been shown.
#[derive(Default)]
pub(super) struct ThreadBodies(BTreeMap<String, (Vec<Source>, Entity<ConversationView>)>);

impl ThreadBodies {
    /// Makes the view of a thread, or gives it the new comments.
    pub fn set(&mut self, thread: &str, sources: Vec<Source>, cx: &mut App) {
        if let Some((shown, view)) = self.0.get_mut(thread) {
            if *shown != sources {
                view.update(cx, |view, cx| view.set_sources(&sources, cx));
                *shown = sources;
            }
            return;
        }
        let menu = commands(cx).show_menu;
        let open = Rc::new(|url: &str, cx: &mut App| super::open_browser(url, cx));
        let view = cx.new(|cx| ConversationView::new(&sources, open, menu, cx).flowing());
        self.0.insert(thread.to_owned(), (sources, view));
    }

    pub fn get(&self, thread: &str) -> Option<Entity<ConversationView>> {
        self.0.get(thread).map(|(_, view)| view.clone())
    }

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.0.retain(|thread, _| keep(thread));
    }
}
