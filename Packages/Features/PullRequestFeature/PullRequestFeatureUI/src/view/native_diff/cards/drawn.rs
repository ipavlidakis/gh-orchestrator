//! The card of a thread. Its height is what GPUI gives it, and the diff makes that
//! much space.

use super::super::NativeDiff;
use crate::commands::{commands, resolve_thread};
use crate::review::Target;
use crate::state::{Resource, State};
use crate::view::{conversation_native::Source, thread_bodies::ThreadBodies, update};
use gh_design_system::{
    ButtonStyle, Palette, StatusTone, button_with_accessible_name, column, icon, label, radius,
    row, status_chip, typography,
};
use gpui::{
    AnyElement, App, Context, Div, Entity, FocusHandle, FontWeight, Role, SharedString, Window,
    canvas, div, prelude::*, px,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// What a button of a card does.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
pub(super) struct Drawn {
    pub bodies: ThreadBodies,
    /// The focus of the header of each card.
    headers: BTreeMap<SharedString, FocusHandle>,
    actions: BTreeMap<String, Actions>,
}

/// What the person may do with a thread, as the state had it at the last change.
struct Actions {
    reply: bool,
    /// `Resolve` or `Unresolve`, when GitHub allows the change.
    resolve: Option<&'static str>,
    idle: bool,
    resolving: bool,
    unconfirmed: bool,
}

impl Actions {
    fn of(state: &State, id: &str) -> Option<Self> {
        let thread = state.file_threads.rows.iter().find(|row| row.id == id)?;
        let allowed = |change: Option<bool>| change == Some(true);
        let resolve = match thread.is_resolved {
            true => allowed(thread.viewer_can_unresolve).then_some("Unresolve conversation"),
            false => allowed(thread.viewer_can_resolve).then_some("Resolve conversation"),
        };
        Some(Self {
            reply: allowed(thread.viewer_can_reply),
            resolve,
            idle: state.writes.phase().is_none(),
            resolving: state.writes.pending_target() == Some(Target::Resolution(id.to_owned())),
            unconfirmed: state.writes.phase() == Some(crate::review::Phase::Uncertain),
        })
    }
}

impl Drawn {
    /// The comments of each card, with the HTML that its payload does not carry.
    pub fn sync(&mut self, state: &State, cards: &Value, cx: &mut App) {
        let cards = cards.as_array().map(Vec::as_slice).unwrap_or_default();
        let comment_html = commands(cx).native_host.comment_html;
        // A pending comment is in no thread. Its card stands for one.
        let thread = |card: &Value| {
            let id = card["threadId"].as_str().or_else(|| card["id"].as_str());
            id.map(str::to_owned)
        };
        let shown: BTreeSet<_> = cards.iter().filter_map(thread).collect();
        self.bodies.retain(|id| shown.contains(id));
        let mut old = std::mem::take(&mut self.headers);
        for card in cards {
            if let Some(id) = card["id"].as_str() {
                let id = SharedString::from(id.to_owned());
                let focus = old.remove(&id);
                let focus = focus.unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                self.headers.insert(id, focus);
            }
        }
        self.actions = shown
            .iter()
            .filter_map(|id| Some((id.clone(), Actions::of(state, id)?)))
            .collect();
        for card in cards {
            let Some(id) = thread(card) else { continue };
            let loaded = state.file_replies.get(&id);
            let comments = card["comments"].as_array().into_iter().flatten();
            let sources = comments
                .map(|comment| {
                    let text = |key: &str| comment[key].as_str().unwrap_or_default();
                    let badges = comment["badges"].as_array().into_iter().flatten();
                    let note: Vec<_> = std::iter::once(text("time"))
                        .chain(badges.filter_map(Value::as_str))
                        .filter(|part| !part.is_empty())
                        .collect();
                    let html = loaded
                        .and_then(|list| list.rows.iter().find(|row| row.id == text("id")))
                        .and_then(|row| row.body_html.clone());
                    Source {
                        id: text("id").to_owned(),
                        author: text("author").to_owned(),
                        note: note.join(" · "),
                        avatar: comment["avatarURL"].as_str().map(str::to_owned),
                        // A comment that waits for its review has no HTML of GitHub.
                        html: html.unwrap_or_else(|| comment_html(text("body"))),
                        markdown: text("body").to_owned(),
                        ..Default::default()
                    }
                })
                .collect();
            self.bodies.set(&id, sources, cx);
        }
    }
}

impl NativeDiff {
    /// The visible cards and their files, at positions in the view.
    pub(in super::super) fn cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(usize, AnyElement)> {
        let height = f64::from(self.bounds.size.height);
        let (_, solid) = (commands(cx).appearance)();
        let p = Palette::for_window(window.appearance(), solid);
        let view = cx.entity();
        self.visible_slots(0., height)
            .filter_map(|(index, y, slot)| {
                let card = self.cards.contents.get(&slot.id)?;
                let (left, width) = self.card_columns(index, slot.column);
                let card = self.drawn_card(&slot.id, card, slot.file_level, p, &view);
                let place = div()
                    .absolute()
                    .left(px(left))
                    .top(px(y as f32))
                    .w(px(width))
                    .py_1()
                    // A click in a card is not a click on the code.
                    .block_mouse_except_scroll()
                    .child(card)
                    .child(measure(slot.id.clone(), view.clone()));
                Some((index, place.into_any_element()))
            })
            .collect()
    }

    fn drawn_card(
        &self,
        id: &SharedString,
        card: &Value,
        file_level: bool,
        p: Palette,
        view: &Entity<Self>,
    ) -> AnyElement {
        let text = |key: &str| card[key].as_str().unwrap_or_default();
        let expanded = card["expanded"] != false;
        let focus = self.cards.drawn.headers.get(id);
        let key = |part: &str| SharedString::from(format!("viewer-thread-{part}:{id}"));
        let (target, toggled) = (view.clone(), id.clone());
        let toggle = gh_design_system::inset_row_control(
            key("toggle"),
            text("label").to_owned(),
            "viewer-thread-toggle",
            p,
            move |cx| target.update(cx, |view, cx| view.toggle_card(&toggled, cx)),
        )
        .aria_expanded(expanded)
        .flex_1()
        .min_w_0()
        .justify_start()
        .gap_1()
        .when_some(focus, |toggle, focus| toggle.track_focus(focus))
        .child(
            icon(
                if expanded {
                    "chevron.down"
                } else {
                    "chevron.right"
                },
                p.secondary,
            )
            .points(12),
        )
        .child(label(
            text("heading").to_owned(),
            typography::METADATA,
            p.secondary,
        ))
        .child(
            label(
                text("location").to_owned(),
                typography::METADATA,
                p.foreground,
            )
            .font_weight(FontWeight::SEMIBOLD),
        );
        let header = row().pr_2().py_1().gap_2().child(toggle).children(
            card["status"]
                .as_str()
                .map(|status| status_chip(key("status"), status, StatusTone::Neutral, p)),
        );
        let mut body = column()
            .id(key("card"))
            .role(Role::Group)
            .aria_label(text("label").to_owned())
            .w_full()
            .gap_0()
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .text_color(p.foreground)
            .child(header);
        if !expanded {
            return body.into_any_element();
        }
        let note = |text: &str| {
            label(text.to_owned(), typography::METADATA, p.secondary)
                .px_3()
                .pt_2()
        };
        body = body.child(div().h(px(1.)).w_full().bg(p.border));
        if file_level && !text("location").is_empty() {
            body = body.child(note("The original line is outside the available diff."));
        }
        let pending = id.strip_prefix("pending-review:");
        let thread = match pending {
            Some(_) => id.to_string(),
            None => text("threadId").to_owned(),
        };
        body = body.children(self.cards.drawn.bodies.get(&thread));
        let footer = match pending {
            Some(annotation) => self.pending_footer(annotation, card, &key, p),
            None => self.thread_footer(&thread, text("location"), focus, &key, p),
        };
        let (loading, error) = (card["loading"] == true, card["error"].as_str());
        if loading || error.is_some() || card["hasMore"] == true {
            let title = match (loading, error) {
                (true, _) => "Loading replies…",
                (false, None) => "Load more replies",
                (false, Some(_)) => "Retry replies",
            };
            let viewer = self.viewer;
            let more = gh_design_system::control(key("replies"), title, p, move |cx| {
                let resource = Resource::FileReplies(thread.clone());
                update(viewer, cx, |view| view.state.next(resource));
            });
            // Filled and with no border, as the button of the macOS card is.
            let more = more
                .bg(p.foreground.opacity(0.07))
                .border_color(p.foreground.opacity(0.));
            body = body.child(row().px_3().pt_2().child(more));
        }
        body.children(error.map(note))
            .children(footer)
            .child(div().h(px(8.)))
            .into_any_element()
    }

    /// Delete of a comment that waits for its review.
    fn pending_footer(
        &self,
        annotation: &str,
        card: &Value,
        key: &impl Fn(&str) -> SharedString,
        p: Palette,
    ) -> Option<Div> {
        let annotation = uuid::Uuid::parse_str(annotation).ok()?;
        let (viewer, idle) = (self.viewer, card["comments"][0]["canDelete"] == true);
        let delete = button_with_accessible_name(
            key("delete"),
            "Delete",
            format!("Delete pending comment, {}", card["location"].as_str()?),
            ButtonStyle::Regular,
            idle,
            p,
            move |_, cx| {
                cx.defer(move |cx| {
                    let host = commands(cx).native_host;
                    // The alert of macOS asks first, and answers as an event.
                    if !host.drawn {
                        return (host.ask_delete)(viewer, &format!("pending-review:{annotation}"));
                    }
                    update(viewer, cx, |view| {
                        view.state.remove_inline_annotation(annotation)
                    })
                })
            },
        );
        Some(row().px_3().pt_2().child(delete))
    }

    /// Reply and Resolve, below the last comment.
    fn thread_footer(
        &self,
        thread: &str,
        place: &str,
        header: Option<&FocusHandle>,
        key: &impl Fn(&str) -> SharedString,
        p: Palette,
    ) -> Option<Div> {
        let actions = self.cards.drawn.actions.get(thread)?;
        let writes = self.writes;
        let reply = actions.reply && writes.discuss;
        let resolve = actions.resolve.filter(|_| writes.resolve);
        if !reply && resolve.is_none() {
            return None;
        }
        let (viewer, idle) = (self.viewer, actions.idle);
        let button = |part: &str, title: &'static str, run: Run| {
            button_with_accessible_name(
                key(part),
                title,
                format!("{} {place}", title.trim_end_matches('…')),
                ButtonStyle::Regular,
                idle,
                p,
                move |window, cx| run(window, cx),
            )
        };
        let header = header.cloned();
        let (answered, resolved) = (thread.to_owned(), thread.to_owned());
        Some(
            row()
                .px_3()
                .pt_2()
                .gap_2()
                // A narrow column of a split diff takes one button in each row.
                .flex_wrap()
                .when(reply, |row| {
                    let run = move |_: &mut Window, cx: &mut App| {
                        let reply = Target::Reply(answered.clone());
                        cx.defer(move |cx| {
                            update(viewer, cx, |view| view.state.writes.open(reply))
                        });
                    };
                    row.child(button("reply", "Reply…", Rc::new(run)))
                })
                .children(resolve.map(|title| {
                    let run = move |window: &mut Window, cx: &mut App| {
                        // The card folds and takes this button with it.
                        if let Some(header) = &header {
                            window.focus(header, cx);
                        }
                        let thread = resolved.clone();
                        cx.defer(move |cx| resolve_thread(viewer, &thread, cx));
                    };
                    button("resolve", title, Rc::new(run))
                }))
                .when(actions.resolving, |row| {
                    row.child(crate::view::write_progress(
                        key("progress"),
                        "Updating the thread",
                        actions.unconfirmed,
                        p,
                    ))
                }),
        )
    }
}

/// Reports the height of the card around it.
fn measure(id: SharedString, view: Entity<NativeDiff>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let height = f32::from(bounds.size.height);
            if view.read(cx).cards.heights.get(&id) != Some(&height) {
                let (view, id) = (view.clone(), id.clone());
                // A change during a layout would not be drawn.
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |view, cx| view.card_measured(id, height, cx));
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::Viewer;
    use crate::view::native_diff::tests::{answer, test_commands};
    use crate::{commands::Commands, host::drawn_host};
    use gpui::{TestAppContext, size};

    #[gpui::test]
    fn a_card_takes_the_space_of_its_comments_and_folds_away(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Commands {
                native_host: drawn_host(),
                ..test_commands()
            })
        });
        let link = "https://github.com/octo-labs/workbench/pull/42/files";
        let mut state = State::new(gh_presentation::Link::parse(link).unwrap());
        let patch = (
            "Sources/Branches.swift",
            "@@ -1,3 +1,3 @@\n a\n b\n c".into(),
        );
        answer(&mut state, "h1", Some(&[patch]));
        let (viewer, cx) = cx.add_window_view(|_, cx| {
            let [focus, footer] = [cx.focus_handle(), cx.focus_handle()];
            Viewer::new(1, state, focus, footer, drawn_host())
        });
        cx.simulate_resize(size(px(1180.), px(1000.)));
        let frames = |cx: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|window, cx| window.simulate_next_frame(cx));
            }
        };
        frames(cx);
        let diff = viewer.read_with(cx, |viewer, _| viewer.native_diff.clone().unwrap());
        let open = diff.read_with(cx, |diff, _| diff.height());
        let id = diff.read_with(cx, |diff, _| {
            diff.cards.contents.keys().next().unwrap().clone()
        });
        diff.update(cx, |diff, cx| diff.toggle_card(&id, cx));
        frames(cx);
        let folded = diff.read_with(cx, |diff, _| diff.height());
        assert!(folded < open - 50., "{folded} {open}");
    }

    fn tree(cx: &mut gpui::VisualTestContext) -> String {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
        }
        cx.update(|window, _| window.debug_a11y_tree_json().unwrap())
    }

    #[gpui::test]
    fn a_card_offers_reply_and_resolve_as_github_allows_them(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Commands {
                native_host: drawn_host(),
                ..test_commands()
            })
        });
        let link = "https://github.com/octo-labs/workbench/pull/42/files";
        let mut state = State::new(gh_presentation::Link::parse(link).unwrap());
        let patch = (
            "Sources/Branches.swift",
            "@@ -1,3 +1,3 @@\n a\n b\n c".into(),
        );
        answer(&mut state, "h1", Some(&[patch]));
        let thread = &mut state.file_threads.rows[0];
        thread.is_resolved = false;
        thread.viewer_can_reply = Some(true);
        thread.viewer_can_resolve = Some(true);
        let (viewer, cx) = cx.add_window_view(|_, cx| {
            let [focus, footer] = [cx.focus_handle(), cx.focus_handle()];
            Viewer::new(1, state, focus, footer, drawn_host())
        });
        cx.simulate_resize(size(px(1180.), px(1000.)));
        cx.simulate_accessibility_activation();
        let shown = tree(cx);
        assert!(shown.contains("\"Reply "), "no Reply");
        assert!(shown.contains("\"Resolve conversation "), "no Resolve");
        assert!(
            !shown.contains("Add reaction"),
            "a reaction without the right"
        );
        viewer.update(cx, |viewer, cx| {
            let comment = &mut viewer.state.file_threads.rows[0].comments.nodes[0];
            comment.viewer_can_react = Some(true);
            // A loaded reply is newer than the copy that came with the thread.
            let lists = viewer.state.file_replies.values_mut();
            for comment in lists.flat_map(|list| &mut list.rows) {
                comment.viewer_can_react = Some(true);
            }
            viewer.state.touch_comments();
            cx.notify();
        });
        assert!(tree(cx).contains("Add reaction"), "no reaction on a card");
        viewer.update(cx, |viewer, cx| {
            let thread = &mut viewer.state.file_threads.rows[0];
            thread.is_resolved = true;
            thread.viewer_can_reply = Some(false);
            thread.viewer_can_unresolve = Some(true);
            viewer.state.touch_comments();
            cx.notify();
        });
        // The resolved thread folded its card.
        let diff = viewer.read_with(cx, |viewer, _| viewer.native_diff.clone().unwrap());
        diff.update(cx, |diff, cx| diff.toggle_card("file-thread:thread-3", cx));
        let shown = tree(cx);
        assert!(!shown.contains("\"Reply "), "a Reply without the right");
        assert!(shown.contains("\"Unresolve conversation "), "no Unresolve");
    }
}
