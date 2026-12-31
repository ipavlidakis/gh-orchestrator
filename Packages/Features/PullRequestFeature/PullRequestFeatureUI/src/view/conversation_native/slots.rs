//! The actions of a comment and of a thread: reactions below a comment, Reply and
//! Resolve at the end of a thread. The viewer says what the person may do.

use super::{ConversationView, render::Painter};
use crate::commands::{react, resolve_thread, update};
use crate::review::{Content, Target};
use crate::view::{PICKER, PickerCancel};
use gh_design_system::{
    BackTab, ButtonStyle, Pill, Tab, button_with_accessible_name, icon, pill_button, row,
};
use gpui::{AnyElement, App, Context, Role, SharedString, Window, div, prelude::*};
use std::collections::BTreeMap;
use std::rc::Rc;

/// What the person may do with the comments and threads of a view.
#[derive(Clone, Default, PartialEq)]
pub struct Answers {
    /// The window that sends the changes.
    pub viewer: u64,
    /// No other change waits for GitHub.
    pub idle: bool,
    pub comments: BTreeMap<String, Reactions>,
    /// The comments that have a link or that the person can delete.
    pub menus: BTreeMap<String, CommentMenu>,
    pub threads: BTreeMap<String, ThreadActions>,
}

#[derive(Clone, Default, PartialEq)]
pub struct Reactions {
    /// The content, how many reacted, and whether the person is one of them.
    pub groups: Vec<(&'static str, u64, bool)>,
    pub can_react: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct CommentMenu {
    pub url: Option<String>,
    pub can_delete: bool,
    /// The time of the comment opens it on GitHub.
    pub permalink: bool,
    pub deleting: bool,
    /// GitHub has yet to confirm the deletion.
    pub unconfirmed: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct ThreadActions {
    pub reply: bool,
    /// The title of the button, when GitHub allows the change.
    pub resolve: Option<&'static str>,
    pub resolving: bool,
    /// GitHub has yet to confirm the change of the thread.
    pub unconfirmed: bool,
}

impl ConversationView {
    /// Takes what the person may do now, and lays the rows out again if it changed.
    pub(crate) fn set_answers(&mut self, answers: Rc<Answers>, cx: &mut Context<Self>) {
        // The views of the threads share one, so the same pointer says nothing changed.
        if !Rc::ptr_eq(&self.answers, &answers) && *self.answers != *answers {
            self.answers = answers;
            let count = self.list.item_count();
            self.list.remeasure_items(0..count);
            cx.notify();
        }
    }
}

/// Tab moves between the buttons of a slot. The view moves only between the links.
pub(super) fn tabbed(child: impl IntoElement) -> gpui::Div {
    div()
        .on_action(|_: &Tab, window: &mut Window, cx: &mut App| {
            window.focus_next(cx);
            cx.stop_propagation();
        })
        .on_action(|_: &BackTab, window: &mut Window, cx: &mut App| {
            window.focus_prev(cx);
            cx.stop_propagation();
        })
        .child(child)
}

/// Below the body of one comment or reply: its reactions. `comment` is the id
/// of GitHub.
pub(super) fn under_comment(painter: &mut Painter<'_, '_>, comment: &str) -> Option<AnyElement> {
    let answers = &painter.view.answers;
    let reactions = answers.comments.get(comment)?;
    if reactions.groups.is_empty() && !reactions.can_react {
        return None;
    }
    let (p, viewer, id) = (painter.p, answers.viewer, comment.to_owned());
    let enabled = reactions.can_react && answers.idle;
    let open = painter.view.picker.as_deref() == Some(comment);
    let focus = (painter.view.picked_from.as_deref() == Some(comment))
        .then(|| painter.view.picker_focus.clone());
    let button_focus = painter.view.picker_focus.clone();
    let view = painter.cx.weak_entity();
    let reaction = |content: &'static str, count: Option<u64>, mine: bool| {
        let (_, picture, name) = Content::ALL.into_iter().find(|one| one.0 == content)?;
        let title = match count {
            Some(count) => format!("{picture} {count}"),
            None => picture.to_owned(),
        };
        let spoken = format!(
            "{} {name} reaction{}",
            if mine { "Remove" } else { "Add" },
            count.map_or_else(String::new, |count| format!(", {count}"))
        );
        let part = if count.is_some() { "group" } else { "pick" };
        let key = SharedString::from(format!("viewer-reaction-{part}:{content}:{id}"));
        let (id, view) = (id.clone(), view.clone());
        let send = move |_: &mut Window, cx: &mut App| {
            view.update(cx, |view, cx| view.close_picker(cx)).ok();
            let id = id.clone();
            cx.defer(move |cx| react(viewer, &id, content, cx));
        };
        let pill = Pill {
            on: mine,
            enabled,
            read_only: !reactions.can_react,
            focus: None,
        };
        Some(tabbed(pill_button(key, spoken, title, pill, p, send)))
    };
    let mine = |content: &str| {
        let group = reactions.groups.iter().find(|group| group.0 == content);
        group.is_some_and(|group| group.2)
    };
    let mut line = row().flex_wrap().gap_1().pt_2().children(
        reactions
            .groups
            .iter()
            .filter_map(|&(content, count, mine)| reaction(content, Some(count), mine)),
    );
    if reactions.can_react {
        let (id, view) = (id.clone(), view.clone());
        let toggle = move |window: &mut Window, cx: &mut App| {
            view.update(cx, |view, cx| view.toggle_picker(&id, window, cx))
                .ok();
        };
        let pill = Pill {
            on: open,
            enabled,
            read_only: false,
            focus: focus.as_ref(),
        };
        line = line.child(tabbed(pill_button(
            SharedString::from(format!("viewer-reaction-add:{comment}")),
            "Add reaction",
            icon("face.smiling", p.secondary),
            pill,
            p,
            toggle,
        )));
        if open {
            let picks = Content::ALL.into_iter();
            line = line.children(picks.filter_map(|(c, ..)| reaction(c, None, mine(c))));
        }
    }
    // The group of the page, with the same name.
    let line = line
        .id(SharedString::from(format!("viewer-reactions:{comment}")))
        .role(Role::Group)
        .aria_label("Comment reactions");
    if !open {
        return Some(line.into_any_element());
    }
    let view = view.clone();
    let cancel = move |_: &PickerCancel, window: &mut Window, cx: &mut App| {
        view.update(cx, |view, cx| view.close_picker(cx)).ok();
        window.focus(&button_focus, cx);
    };
    let view = painter.cx.weak_entity();
    Some(
        line.key_context(PICKER)
            .on_action(cancel)
            // As on the page, a click elsewhere closes it.
            .on_mouse_down_out(move |_, _, cx| {
                view.update(cx, |view, cx| view.close_picker(cx)).ok();
            })
            .into_any_element(),
    )
}

/// The footer of a thread, after "Load more replies": Reply and Resolve.
/// `thread` is the id of GitHub.
pub(super) fn thread_end(painter: &mut Painter<'_, '_>, thread: &str) -> Vec<AnyElement> {
    let answers = &painter.view.answers;
    let Some(actions) = answers.threads.get(thread) else {
        return Vec::new();
    };
    let (p, viewer, idle) = (painter.p, answers.viewer, answers.idle);
    let key = |part: &str| SharedString::from(format!("viewer-thread-end-{part}:{thread}"));
    let mut out = Vec::new();
    if actions.reply {
        let thread = thread.to_owned();
        let reply = move |_: &mut Window, cx: &mut App| {
            let reply = Target::Reply(thread.clone());
            cx.defer(move |cx| update(viewer, cx, |viewer| viewer.state.writes.open(reply)));
        };
        let button = button_with_accessible_name(
            key("reply"),
            "Reply…",
            "Reply",
            ButtonStyle::Regular,
            idle,
            p,
            reply,
        );
        out.push(tabbed(button).into_any_element());
    }
    if let Some(title) = actions.resolve {
        let thread = thread.to_owned();
        let resolve = move |_: &mut Window, cx: &mut App| {
            let thread = thread.clone();
            cx.defer(move |cx| resolve_thread(viewer, &thread, cx));
        };
        let button = button_with_accessible_name(
            key("resolve"),
            title,
            title,
            ButtonStyle::Regular,
            idle,
            p,
            resolve,
        );
        out.push(tabbed(button).into_any_element());
    }
    if actions.resolving {
        let name = "Updating the thread";
        out.push(super::super::write_progress(
            key("progress"),
            name,
            actions.unconfirmed,
            p,
        ));
    }
    out
}

impl ConversationView {
    pub(super) fn toggle_picker(
        &mut self,
        comment: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.picker.as_deref() == Some(comment) {
            return self.close_picker(cx);
        }
        self.picker = Some(comment.to_owned());
        self.picked_from = Some(comment.to_owned());
        // A click does not move the focus, and Escape works only from inside the picker.
        window.focus(&self.picker_focus, cx);
        self.remeasure(cx);
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.remeasure(cx);
        }
    }

    fn remeasure(&mut self, cx: &mut Context<Self>) {
        let count = self.list.item_count();
        self.list.remeasure_items(0..count);
        cx.notify();
    }
}
