//! What the viewer draws itself on a system without a document renderer: the description,
//! the timeline, and the comments of each thread.

use super::*;
use crate::commands::{commands, open_link, set_task};
use crate::wire::Actor;
use conversation_native::{BROWSER, ConversationView, Head, METHOD, Source, TASK};
use gpui::{AnyElement, Entity, KeyDownEvent};
use pull_request_feature_core::document::{status, subtitle};
use status_header::status_card_event;
use std::rc::Rc;

impl Viewer {
    /// The document of the Conversation section.
    pub(super) fn conversation_body(&mut self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        if !self.host.pages {
            return self.doc_panel(p).into_any_element();
        }
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(p.content)
            .child(self.drawn_conversation(cx))
            .into_any_element()
    }

    /// The keys that scroll the Conversation also work before it has the focus,
    /// as on macOS. The Conversation takes them itself when it has it.
    pub(super) fn scroll_keys(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        let dialog = self.sheet.is_some()
            || self.question.is_some()
            || self.rename.is_some()
            || self.delete_question.is_some();
        if dialog
            || self.state.section != Section::Conversation
            || modifiers.control
            || modifiers.alt
            || modifiers.platform
        {
            return;
        }
        if let Some((_, view)) = &self.conversation_view {
            let key = event.keystroke.key.as_str();
            if view.update(cx, |view, cx| view.scroll_key(key, cx)) {
                cx.stop_propagation();
            }
        }
    }

    fn drawn_conversation(&mut self, cx: &mut Context<Self>) -> Entity<ConversationView> {
        // Reads that leave the version can still change the header.
        let shown = (self.state.conversation_version, self.head());
        if let Some((old, view)) = &self.conversation_view {
            let view = view.clone();
            if *old != shown {
                let sources = self.sources();
                let filtered = self.state.activity_filter.is_some();
                view.update(cx, |view, cx| view.show(&sources, filtered, cx));
                self.conversation_view = Some((shown, view.clone()));
            }
            self.reveal_focus(&view, cx);
            return view;
        }
        let sources = self.sources();
        let menu = commands(cx).show_menu;
        let id = self.id;
        let open = Rc::new(move |url: &str, cx: &mut App| {
            if let Some(task) = url.strip_prefix(TASK) {
                let task = task.to_owned();
                cx.defer(move |cx| set_task(id, &task, cx));
            } else if url == "rename:" {
                cx.defer(move |cx| rename::open(id, cx));
            } else if let Some(section) = url.strip_prefix("section:") {
                status_card_event(id, "status-section", section, cx);
            } else if let Some(title) = url.strip_prefix("action:") {
                status_card_event(id, "status-action", title, cx);
            } else if let Some(method) = url.strip_prefix(METHOD) {
                status_card_event(id, "status-method", method, cx);
            } else if let Some(thread) = url.strip_prefix("thread:") {
                let thread = thread.to_owned();
                update(id, cx, move |view| view.open_thread(&thread));
            } else if let Some(thread) = url.strip_prefix("replies:") {
                let resource = Resource::Replies(thread.to_owned());
                update(id, cx, |view| view.state.next(resource));
            } else if let Some(url) = url.strip_prefix(BROWSER) {
                open_browser(url, cx);
            } else {
                open_link(url, cx);
            }
        });
        let (pictures, shots) = (self.avatars.clone(), self.shots.clone());
        let view = cx.new(|cx| {
            ConversationView::new(&sources, open, menu, cx).with_pictures(pictures, shots)
        });
        self.conversation_view = Some((shown, view.clone()));
        self.reveal_focus(&view, cx);
        view
    }

    /// Shows the comment that a link or the activity names.
    fn reveal_focus(&self, view: &Entity<ConversationView>, cx: &mut Context<Self>) {
        if let Some(comment) = &self.state.comment_focus {
            let navigation = self.state.comment_navigation;
            view.update(cx, |view, cx| view.reveal_comment(navigation, comment, cx));
        }
    }

    /// The title, state, branches and status, as the header of the page.
    fn head(&self) -> Option<Head> {
        let summary = self.state.summary.as_ref()?;
        let page = self.state.link.canonical_url(Section::Conversation);
        let repository = page.split("/pull/").next().unwrap_or_default();
        let branch = |name: &String| {
            let path = percent_encode(name);
            (name.clone(), format!("{repository}/tree/{path}"))
        };
        Some(Head {
            title: summary.title.clone(),
            number: self.state.link.address.number,
            rename: self.host.writes.title
                && !self.state.ended
                && self.state.can_edit(crate::review::Field::Title),
            line: subtitle(&self.state, summary, self.host.relative_time),
            base: branch(&summary.base_ref_name),
            head: branch(&summary.head_ref_name),
            status: status(&self.state, self.merge.method, self.merge.bypass),
        })
    }

    /// The header, the description, then the timeline that the activity filter
    /// leaves, newest first.
    pub(super) fn sources(&self) -> Vec<Source> {
        let name = |author: Option<&Actor>| {
            author
                .map_or("Deleted user", |author| author.login.as_str())
                .to_owned()
        };
        // GitHub links an app's account below /apps/.
        let bot = |author: Option<&Actor>| {
            author
                .and_then(|author| author.url.as_deref())
                .is_some_and(|url| url.starts_with("https://github.com/apps/"))
        };
        let head = self.head().map(|head| Source {
            id: "head".into(),
            head: Some(head),
            ..Default::default()
        });
        let summary = self.state.summary.as_ref().map(|summary| {
            let author = summary.author.as_ref();
            Source {
                id: "summary".into(),
                author: name(author),
                note: summary
                    .created_at
                    .map(self.host.relative_time)
                    .unwrap_or_default(),
                bot: bot(author),
                avatar: author.and_then(|author| author.avatar_url.clone()),
                html: summary.body_html.clone().unwrap_or_default(),
                markdown: summary.body.clone(),
                tasks: self.edits_tasks("summary"),
                pending: self.state.pending_task("summary"),
                ..Default::default()
            }
        });
        let mut rows = page::timeline(&self.state, self.host.relative_time);
        for row in &mut rows {
            row.tasks = self.edits_tasks(&row.id);
            row.pending = self.state.pending_task(&row.id);
        }
        head.into_iter().chain(summary).chain(rows).collect()
    }

    fn edits_tasks(&self, row: &str) -> bool {
        self.host.writes.tasks && !self.state.ended && self.state.can_edit_tasks(row)
    }
}

/// A branch name as the path of an address. The slashes stay.
fn percent_encode(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
#[path = "drawn/answer_tests.rs"]
mod answer_tests;
mod page;
#[cfg(test)]
pub(super) mod tests;
