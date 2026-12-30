//! What the viewer draws itself on a system without a document renderer: the description,
//! the timeline, and the comments of each thread.

use super::*;
use crate::commands::{commands, open_link};
use crate::wire::{Actor, Thread};
use conversation_native::{BROWSER, ConversationView, Head, Source};
use gh_design_system::column;
use gpui::{AnyElement, Entity};
use pull_request_feature_core::document::{status, subtitle};
use status_header::status_card_event;
use std::rc::Rc;

impl Viewer {
    /// The document of the Conversation section.
    pub(super) fn conversation_body(&mut self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        if !self.host.drawn {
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

    fn drawn_conversation(&mut self, cx: &mut Context<Self>) -> Entity<ConversationView> {
        // Reads that leave the version can still change the header.
        let shown = (self.state.conversation_version, self.head());
        if let Some((old, view)) = &self.conversation_view {
            let view = view.clone();
            if *old != shown {
                let sources = self.sources();
                view.update(cx, |view, cx| view.set_sources(&sources, cx));
                self.conversation_view = Some((shown, view.clone()));
            }
            self.reveal_focus(&view, cx);
            return view;
        }
        let sources = self.sources();
        let menu = commands(cx).show_menu;
        let id = self.id;
        let open = Rc::new(move |url: &str, cx: &mut App| {
            if let Some(section) = url.strip_prefix("section:") {
                status_card_event(id, "status-section", section, cx);
            } else if let Some(title) = url.strip_prefix("action:") {
                status_card_event(id, "status-action", title, cx);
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
                ..Default::default()
            }
        });
        let rows = page::timeline(&self.state, self.host.relative_time);
        head.into_iter().chain(summary).chain(rows).collect()
    }

    /// Gives each thread of Comments a view of its loaded comments.
    pub(super) fn sync_thread_bodies(&mut self, cx: &mut App) {
        let time = self.host.relative_time;
        let rows = &self.state.threads.rows;
        self.thread_bodies.pictures = self.avatars.clone();
        self.thread_bodies.shots = self.shots.clone();
        self.thread_bodies
            .retain(|id| rows.iter().any(|thread| thread.id == id));
        for thread in rows {
            let list = self.state.replies.get(&thread.id);
            let comments = list.map_or(&thread.comments.nodes, |list| &list.rows);
            let sources = comments
                .iter()
                .map(|comment| {
                    let name = comment
                        .author
                        .as_ref()
                        .map_or("Deleted user", |author| author.login.as_str());
                    Source {
                        id: comment.id.clone(),
                        author: name.into(),
                        note: time(comment.created_at),
                        avatar: comment
                            .author
                            .as_ref()
                            .and_then(|author| author.avatar_url.clone()),
                        html: comment.body_html.clone().unwrap_or_default(),
                        markdown: comment.body.clone(),
                        ..Default::default()
                    }
                })
                .collect();
            self.thread_bodies.set(&thread.id, sources, cx);
        }
    }

    /// Every loaded comment of a thread.
    pub(super) fn thread_comments(&self, thread: &Thread, p: Palette) -> Div {
        let id = self.id;
        let list = self.state.replies.get(&thread.id);
        let more = list.map_or(thread.comments.page_info.has_next_page, |list| {
            list.paging.next.is_some()
        });
        let mut content = column()
            .gap_2()
            .pb_3()
            .w_full()
            .children(self.thread_bodies.get(&thread.id));
        if more {
            let thread = thread.id.clone();
            content = content.child(div().px_3().child(gh_design_system::control(
                gpui::SharedString::from(format!("viewer-comment-replies:{thread}")),
                "Load replies",
                p,
                move |cx| {
                    let resource = Resource::Replies(thread.clone());
                    update(id, cx, |view| view.state.next(resource));
                },
            )));
        }
        content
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

mod page;
#[cfg(test)]
mod tests;
