//! The comments of a review thread, drawn with the Markdown view of the Conversation.

use super::conversation_native::{Answers, BROWSER, ConversationView, Source};
use super::pictures::{Pictures, Shots};
use crate::commands::commands;
use gpui::{App, AppContext, Entity};
use std::{collections::BTreeMap, rc::Rc};

/// One view for each thread that has been shown.
#[derive(Default)]
pub(super) struct ThreadBodies {
    views: BTreeMap<String, (Vec<Source>, Entity<ConversationView>)>,
    /// Of the viewer that shows the threads.
    pub pictures: Pictures,
    pub shots: Rc<Shots>,
    answers: Rc<Answers>,
}

impl ThreadBodies {
    /// Makes the view of a thread, or gives it the new comments.
    pub fn set(&mut self, thread: &str, sources: Vec<Source>, cx: &mut App) {
        if let Some((shown, view)) = self.views.get_mut(thread) {
            if *shown != sources {
                view.update(cx, |view, cx| view.set_sources(&sources, cx));
                *shown = sources;
            }
            return;
        }
        let menu = commands(cx).show_menu;
        let open = Rc::new(|url: &str, cx: &mut App| match url.strip_prefix(BROWSER) {
            Some(url) => super::open_browser(url, cx),
            // A link in a card of macOS goes to the browser.
            None if !commands(cx).native_host.drawn => super::open_browser(url, cx),
            None => crate::commands::open_link(url, cx),
        });
        let (pictures, shots) = (self.pictures.clone(), self.shots.clone());
        let view = cx.new(|cx| {
            ConversationView::new(&sources, open, menu, cx)
                .flowing()
                .with_pictures(pictures, shots)
        });
        self.views.insert(thread.to_owned(), (sources, view));
    }

    pub fn get(&self, thread: &str) -> Option<Entity<ConversationView>> {
        self.views.get(thread).map(|(_, view)| view.clone())
    }

    /// Says what the person may do with the comments of every thread.
    pub fn answer(&mut self, answers: Answers, cx: &mut App) {
        if *self.answers != answers {
            self.answers = Rc::new(answers);
        }
        for (_, view) in self.views.values() {
            view.update(cx, |view, cx| view.set_answers(self.answers.clone(), cx));
        }
    }

    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.views.retain(|thread, _| keep(thread));
    }
}
