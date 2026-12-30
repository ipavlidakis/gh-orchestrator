//! What the viewer draws itself on a system without a document renderer: the description,
//! the comments and reviews, and the comments of each thread. Timeline events and the
//! status card are not drawn yet.

use super::*;
use crate::commands::commands;
use crate::wire::{Actor, Thread};
use conversation_native::{ConversationView, Source};
use gh_design_system::column;
use gpui::{AnyElement, Entity};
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
        let version = self.state.conversation_version;
        if let Some((shown, view)) = &self.conversation_view {
            let view = view.clone();
            if *shown != version {
                let sources = self.sources();
                view.update(cx, |view, cx| view.set_sources(&sources, cx));
                self.conversation_view = Some((version, view.clone()));
            }
            return view;
        }
        let sources = self.sources();
        let menu = commands(cx).show_menu;
        let open = Rc::new(|url: &str, cx: &mut App| open_browser(url, cx));
        let view = cx.new(|cx| ConversationView::new(&sources, open, menu, cx));
        self.conversation_view = Some((version, view.clone()));
        view
    }

    /// The description, then the comments and the reviews with text, newest first.
    pub(super) fn sources(&self) -> Vec<Source> {
        let byline = |author: Option<&Actor>, did: &str, time: f64| {
            let name = author.map_or("Deleted user", |author| author.login.as_str());
            format!("{name} {did} · {}", (self.host.relative_time)(time))
        };
        let summary = self.state.summary.as_ref().map(|summary| {
            let name = summary.author.as_ref();
            Source {
                id: "summary".into(),
                author: match summary.created_at {
                    Some(time) => byline(name, "opened", time),
                    None => name.map_or_else(String::new, |author| author.login.clone()),
                },
                html: summary.body_html.clone().unwrap_or_default(),
                markdown: summary.body.clone(),
            }
        });
        let rows = self.state.activity.rows.iter().rev().filter_map(|row| {
            let did = match (row.kind.as_str(), row.state.as_deref()) {
                ("IssueComment", _) => "commented",
                ("PullRequestReview", Some("APPROVED")) => "approved",
                ("PullRequestReview", Some("CHANGES_REQUESTED")) => "requested changes",
                ("PullRequestReview", _) => "reviewed",
                _ => return None,
            };
            // A review without text still says who approved.
            if row.body.is_empty() && matches!(did, "commented" | "reviewed") {
                return None;
            }
            Some(Source {
                id: row.id.clone(),
                author: byline(row.author.as_ref(), did, row.created_at),
                html: row.body_html.clone().unwrap_or_default(),
                markdown: row.body.clone(),
            })
        });
        summary.into_iter().chain(rows).collect()
    }

    /// Gives each thread of Comments a view of its loaded comments.
    pub(super) fn sync_thread_bodies(&mut self, cx: &mut App) {
        let time = self.host.relative_time;
        let rows = &self.state.threads.rows;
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
                        author: format!("{name} · {}", time(comment.created_at)),
                        html: comment.body_html.clone().unwrap_or_default(),
                        markdown: comment.body.clone(),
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

#[cfg(test)]
mod tests;
