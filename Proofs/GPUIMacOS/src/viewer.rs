use gpui::{Context, FocusHandle, Focusable, FontWeight, Role, Window, div, prelude::*, px, rgb};
use std::cell::Cell;
use std::time::Duration;

use crate::platform::{self, Document, Editor, Event};
use crate::{BackTab, Cancel, Palette, Shell, Tab, control, keyboard, quit, row, surface};

thread_local! {
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

fn next_revision() -> u64 {
    REVISION.with(|revision| {
        let next = revision.get() + 1;
        revision.set(next);
        next
    })
}

#[derive(Clone, Copy)]
enum Side {
    Old,
    New,
}

impl Side {
    fn read(value: i32, line: i32) -> Option<Self> {
        match (value, line) {
            (1, 1..=4) => Some(Self::Old),
            (2, 1..=5) => Some(Self::New),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Old => "old",
            Self::New => "new",
        }
    }
}

fn describe_lines(event: Event) -> Option<String> {
    let first = Side::read(event.first_side, event.start)?.label();
    let last = Side::read(event.last_side, event.end)?.label();
    Some(if first != last {
        format!(
            "{} line {} to {} line {}",
            first, event.start, last, event.end
        )
    } else if event.start == event.end {
        format!("{first} line {}", event.start)
    } else {
        format!(
            "{first} lines {}–{}",
            event.start.min(event.end),
            event.start.max(event.end)
        )
    })
}

enum ReturnTo {
    Conversation,
    Files,
    Review,
}

struct Composer {
    editor: Editor,
    return_to: ReturnTo,
    attempt: u64,
    pending: bool,
    rejected: bool,
}

pub struct Viewer {
    revision: Option<u64>,
    files: bool,
    conversation: Option<Document>,
    diff: Option<Document>,
    selection: Option<String>,
    document_error: bool,
    focus: FocusHandle,
    review: FocusHandle,
    selected_lines: FocusHandle,
    composer: Option<Composer>,
    draft: String,
    receipt: bool,
}

impl Viewer {
    pub fn new(files: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            revision: Some(next_revision()),
            files,
            conversation: None,
            diff: None,
            selection: None,
            document_error: false,
            focus: cx.focus_handle(),
            review: cx.focus_handle().tab_stop(true),
            selected_lines: cx.focus_handle().tab_stop(true),
            composer: None,
            draft: String::new(),
            receipt: false,
        };
        window.focus(&viewer.focus, cx);
        viewer.select(files, window, cx);
        viewer
    }

    pub fn select(&mut self, files: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_some() {
            return;
        }
        if self.files != files && self.document_has_focus(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.files = files;
        if files {
            platform::log(c"files-requested");
        }
        let Some(revision) = self.revision else {
            return;
        };
        let (document, kind) = if files {
            (&mut self.diff, platform::FILES)
        } else {
            (&mut self.conversation, platform::CONVERSATION)
        };
        document.get_or_insert_with(|| Document::new(kind, revision, window, cx));
        cx.notify();
    }

    fn active_document(&self) -> Option<&Document> {
        if self.files {
            self.diff.as_ref()
        } else {
            self.conversation.as_ref()
        }
    }

    fn document_has_focus(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.active_document()
            .is_some_and(|document| document.native().focus_handle(cx).is_focused(window))
    }

    fn hold_callbacks(&self) {
        for document in [&self.conversation, &self.diff].into_iter().flatten() {
            document.hold_callback();
        }
    }

    pub fn close(&mut self) {
        if self.revision.take().is_none() {
            return;
        }
        self.hold_callbacks();
        self.conversation = None;
        self.diff = None;
        self.composer = None;
        platform::log(c"viewer-closed");
    }

    fn replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_some() {
            return;
        }
        if self.document_has_focus(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.hold_callbacks();
        self.revision = Some(next_revision());
        self.conversation = None;
        self.diff = None;
        self.selection = None;
        self.document_error = false;
        self.receipt = false;
        self.select(self.files, window, cx);
        platform::log(c"revision-replaced");
    }

    fn compose(&mut self, return_to: ReturnTo, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.is_some() {
            return;
        }
        self.receipt = false;
        let editor = Editor::new(&self.draft, window, cx);
        let input = editor.native();
        input.reserve_action::<Tab>();
        input.reserve_action::<BackTab>();
        input.reserve_action::<Cancel>();
        self.composer = Some(Composer {
            editor,
            return_to,
            attempt: next_revision(),
            pending: false,
            rejected: false,
        });
        self.focus_editor(window, cx);
        cx.notify();
        platform::log(c"review-opened");
    }

    fn focus_editor(&self, window: &Window, cx: &Context<Self>) {
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            this.update(cx, |viewer, cx| {
                if let Some(composer) = &viewer.composer {
                    window.focus(&composer.editor.native().focus_handle(cx), cx);
                    composer.editor.focus();
                }
            })
            .ok();
        });
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>, save: bool) {
        let Some(composer) = self.composer.take() else {
            return;
        };
        if save {
            if let Some(draft) = composer.editor.read() {
                self.draft = draft;
            }
        }
        let this = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            this.update(cx, |viewer, cx| match composer.return_to {
                ReturnTo::Conversation => {
                    if let Some(document) = &viewer.conversation {
                        window.focus(&document.native().focus_handle(cx), cx);
                        document.focus();
                    }
                }
                ReturnTo::Files => window.focus(&viewer.selected_lines, cx),
                ReturnTo::Review => window.focus(&viewer.review, cx),
            })
            .ok();
        });
        cx.notify();
        platform::log(c"review-dismissed");
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = &mut self.composer else {
            return;
        };
        if composer.pending {
            return;
        }
        let Some(draft) = composer
            .editor
            .read()
            .filter(|draft| !draft.trim().is_empty())
        else {
            return;
        };
        self.draft = draft;
        composer.pending = true;
        let attempt = composer.attempt;
        let success = composer.rejected;
        let revision = self.revision;
        let clock = cx.background_executor().timer(Duration::from_millis(250));
        cx.spawn_in(window, async move |this, cx| {
            clock.await;
            cx.update(|window, cx| {
                this.update(cx, |viewer, cx| {
                    let Some(composer) = &mut viewer.composer else {
                        return;
                    };
                    if viewer.revision != revision
                        || composer.attempt != attempt
                        || !composer.pending
                    {
                        platform::log(c"stale-fixture-receipt-rejected");
                        return;
                    }
                    composer.pending = false;
                    if success {
                        viewer.receipt = true;
                        viewer.draft.clear();
                        viewer.dismiss(window, cx, false);
                        platform::log(c"fixture-review-receipt");
                    } else {
                        composer.rejected = true;
                        viewer.focus_editor(window, cx);
                        platform::log(c"fixture-review-rejected-draft-retained");
                    }
                    cx.notify();
                })
                .ok();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event.action {
            platform::DRIVE_CLOSE => {
                self.close();
                window.remove_window();
                return;
            }
            platform::DRIVE_REPLACE => return self.replace(window, cx),
            platform::DRIVE_REVIEW => return self.compose(ReturnTo::Review, window, cx),
            platform::DRIVE_CAPTURE => {
                let file = if self.composer.is_some() {
                    "gpui-composer.png"
                } else if self.files {
                    "gpui-viewer-files.png"
                } else {
                    "gpui-viewer-conversation.png"
                };
                crate::capture_frame(window, file);
                if self.composer.is_none() {
                    if let Some(document) = self.active_document() {
                        document.capture();
                    }
                }
                return;
            }
            _ => {}
        }
        if self.revision != Some(event.revision) {
            if event.action == platform::DEFERRED {
                platform::log(c"stale-document-completion-rejected");
            }
            return;
        }
        let active = event.kind
            == if self.files {
                platform::FILES
            } else {
                platform::CONVERSATION
            };
        match event.action {
            platform::REPLY if active && !self.files => {
                self.compose(ReturnTo::Conversation, window, cx)
            }
            platform::SELECTION if active && self.files && self.composer.is_none() => {
                self.selection = describe_lines(event);
                if let Some(selection) = &self.selection {
                    eprintln!("line-selection {selection}");
                }
            }
            platform::CLEAR_SELECTION if active => self.selection = None,
            platform::TAB_EXIT if active && self.composer.is_none() => {
                if let Some(document) = self.active_document() {
                    window.focus(&document.native().focus_handle(cx), cx);
                }
                if event.start == 0 {
                    window.focus_next(cx);
                } else {
                    window.focus_prev(cx);
                }
            }
            platform::DOCUMENT_ERROR if active => {
                self.document_error = true;
                platform::log(c"document-error");
            }
            platform::USEFUL_DIFF if active => {
                platform::report_metal(window, platform::VIEWER);
                platform::log(c"useful-diff");
                if cx.global::<Shell>().smoke {
                    cx.defer(quit);
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Viewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::current();
        let this = cx.weak_entity();
        let button = |label, id, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            control(id, label, palette, Role::Button, move |window, cx| {
                this.update(cx, |viewer, cx| action(viewer, window, cx))
                    .ok();
            })
        };
        let root = keyboard(surface(palette), &self.focus, cx);
        if let Some(composer) = &self.composer {
            let editor = composer.editor.native();
            let editor_focus = editor.focus_handle(cx).tab_stop(true);
            return root
                .on_action(
                    cx.listener(|viewer, _: &Cancel, window, cx| viewer.dismiss(window, cx, true)),
                )
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(480.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p(px(14.))
                        .border_1()
                        .border_color(palette.border)
                        .rounded(px(10.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Submit review"),
                        )
                        .child(
                            editor
                                .into_element()
                                .id("review-input")
                                .track_focus(&editor_focus)
                                .w_full()
                                .h(px(168.)),
                        )
                        .when(composer.rejected, |panel| {
                            panel.child("Fixture submission failed. Your draft is still here.")
                        })
                        .child(
                            row()
                                .child(button("Cancel", "cancel", |viewer, window, cx| {
                                    viewer.dismiss(window, cx, true)
                                }))
                                .child(button("Submit review", "submit", Self::submit).when(
                                    composer.pending,
                                    |action| {
                                        action
                                            .aria_label("Submitting review")
                                            .text_color(palette.secondary)
                                    },
                                )),
                        ),
                );
        }
        let message = if self.document_error {
            "Could not render the fixture document"
        } else if self.receipt {
            "Fixture review saved"
        } else {
            self.selection.as_deref().unwrap_or("")
        };
        root.child(
            div()
                .flex_none()
                .h(px(18.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Add a fixture line"),
        )
        .child(
            row()
                // Keep the viewport at 932 × 514 points for the shared control.
                .pb(px(1.))
                .child(
                    button("Conversation", "conversation", |viewer, window, cx| {
                        viewer.select(false, window, cx)
                    })
                    .aria_selected(!self.files),
                )
                .child(
                    button("Files changed", "files", |viewer, window, cx| {
                        viewer.select(true, window, cx)
                    })
                    .aria_selected(self.files),
                )
                .child(div().flex_1())
                .child(
                    button("Review", "review", |viewer, window, cx| {
                        viewer.compose(ReturnTo::Review, window, cx)
                    })
                    .track_focus(&self.review),
                ),
        )
        .child(div().flex_1().min_h_0().overflow_hidden().when_some(
            self.active_document(),
            |panel, document| {
                let native = document.native();
                let focus = native.focus_handle(cx).tab_stop(true);
                panel.child(native.into_element().id("document").track_focus(&focus))
            },
        ))
        .child(
            row()
                .when(self.files && self.selection.is_some(), |footer| {
                    footer.child(
                        button(
                            "Review selected lines",
                            "selected-lines",
                            |viewer, window, cx| {
                                viewer.compose(ReturnTo::Files, window, cx);
                            },
                        )
                        .track_focus(&self.selected_lines),
                    )
                })
                .child(
                    div()
                        .text_color(if self.document_error {
                            rgb(0xb4202b)
                        } else {
                            palette.secondary
                        })
                        .child(message.to_owned()),
                )
                .child(div().flex_1())
                .child(button("Change revision", "replace", Self::replace))
                .child(button("Close", "close", |viewer, window, _| {
                    viewer.close();
                    window.remove_window();
                })),
        )
    }
}
