//! What the viewer draws itself on a system without a document renderer: the description,
//! the timeline, and the comments of each thread.

use super::*;
use crate::commands::commands;
use crate::wire::{Activity, Actor, Thread};
use conversation_native::{ConversationView, Event, Source};
use gh_design_system::column;
use gpui::{AnyElement, Entity};
use pull_request_feature_core::document::event_text;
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

    /// The description, then the timeline that the activity filter leaves, newest first.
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
                event: None,
            }
        });
        let hidden = self.state.hidden_activity();
        let rows = self.state.activity.rows.iter().rev();
        let rows = rows.filter(|row| !hidden.contains(&row.id.as_str()));
        let rows = rows.filter_map(|row| {
            let did = match (row.kind.as_str(), row.state.as_deref()) {
                ("IssueComment", _) => "commented",
                ("PullRequestReview", Some("APPROVED")) => "approved",
                ("PullRequestReview", Some("CHANGES_REQUESTED")) => "requested changes",
                ("PullRequestReview", _) => "reviewed",
                _ => return Some(self.event_source(row)),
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
                event: None,
            })
        });
        summary.into_iter().chain(rows).collect()
    }

    /// A commit or a change of the pull request, on one line.
    fn event_source(&self, row: &Activity) -> Source {
        let time = (self.host.relative_time)(row.created_at);
        let mut links = Vec::new();
        let mut link = |text: &str, url: Option<&String>| {
            if let Some(url) = url {
                links.push((0..text.len(), url.clone()));
            }
        };
        let (symbol, line) = if row.kind == "PullRequestCommit" {
            link(&row.body, row.url.as_ref());
            let sha: String = row.id.chars().take(7).collect();
            let line = format!("{} · {time} · {sha}", row.body);
            ("smallcircle.filled.circle", line)
        } else {
            let author = row.author.as_ref();
            let name = author.map_or("Deleted user", |author| author.login.as_str());
            link(name, author.and_then(|author| author.url.as_ref()));
            let line = format!("{name} {} · {time}", event_text(row));
            ("arrow.triangle.branch", line)
        };
        Source {
            id: row.id.clone(),
            author: String::new(),
            html: String::new(),
            markdown: line,
            event: Some(Event { symbol, links }),
        }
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
                        event: None,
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
