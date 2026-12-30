//! The card of a thread for a system without a document renderer. It only reads.
//! Its height is what GPUI gives it, and the diff makes that much space.

use super::super::NativeDiff;
use crate::commands::commands;
use crate::state::{Resource, State};
use crate::view::{conversation_native::Source, thread_bodies::ThreadBodies, update};
use gh_design_system::{
    Palette, StatusTone, column, icon, label, radius, row, status_chip, typography,
};
use gpui::{
    AnyElement, App, Context, Entity, FontWeight, SharedString, Window, canvas, div, prelude::*, px,
};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Drawn {
    pub bodies: ThreadBodies,
    collapsed: BTreeSet<SharedString>,
}

impl Drawn {
    /// The comments of each card, with the HTML that its payload does not carry.
    pub fn sync(&mut self, state: &State, cards: &Value, cx: &mut App) {
        let cards = cards.as_array().map(Vec::as_slice).unwrap_or_default();
        let thread = |card: &Value| card["threadId"].as_str().map(str::to_owned);
        let shown: BTreeSet<_> = cards.iter().filter_map(thread).collect();
        self.bodies.retain(|id| shown.contains(id));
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
                        html: html.unwrap_or_default(),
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
    pub(super) fn drawn_cards(
        &mut self,
        height: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(usize, AnyElement)> {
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
        let expanded = !self.cards.drawn.collapsed.contains(id);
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
        let thread = text("threadId").to_owned();
        body = body.children(self.cards.drawn.bodies.get(&thread));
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
            body = body.child(row().px_3().pt_2().child(more));
        }
        body.children(error.map(note))
            .child(div().h(px(8.)))
            .into_any_element()
    }

    fn toggle_card(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        if !self.cards.drawn.collapsed.remove(id) {
            self.cards.drawn.collapsed.insert(id.clone());
        }
        cx.notify();
    }

    /// The height that a card took in the last layout.
    fn card_measured(&mut self, id: SharedString, height: f32, cx: &mut Context<Self>) {
        if self.cards.heights.insert(id, height) != Some(height) {
            self.arrange(|_| {});
            cx.notify();
        }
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
            let [focus, document, footer] =
                [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
            Viewer::new(1, state, focus, document, footer, drawn_host())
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
}
