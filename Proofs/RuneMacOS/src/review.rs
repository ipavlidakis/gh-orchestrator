use crate::platform::{self, Document, Surface};
use crate::{button, label, surface};
use rune::{Color, Cx, El, NativeView, TextEdit, TextStyle, Tx, el, row, text_input};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    start: i32,
    end: i32,
    first: Side,
    last: Side,
}

impl Selection {
    fn read(start: i32, end: i32, first: i32, last: i32) -> Option<Self> {
        let first = Side::read(first, start)?;
        let last = Side::read(last, end)?;
        let (start, end) = if first == last && start > end {
            (end, start)
        } else {
            (start, end)
        };
        Some(Self {
            start,
            end,
            first,
            last,
        })
    }

    fn description(self) -> String {
        if self.first == self.last {
            if self.start == self.end {
                return format!("{} line {}", self.first.label(), self.start);
            }
            return format!("{} lines {}–{}", self.first.label(), self.start, self.end);
        }
        format!(
            "{} line {} to {} line {}",
            self.first.label(),
            self.start,
            self.last.label(),
            self.end
        )
    }
}

struct Host {
    slot: NativeView,
    document: Option<Document>,
}

impl Host {
    fn new() -> Self {
        Self {
            slot: NativeView::new(),
            document: None,
        }
    }

    fn load(&mut self, kind: Surface, revision: u64) {
        if self.document.is_none() {
            self.document = Document::mount(&self.slot, kind, revision, crate::native_action);
            if self.document.is_none() {
                platform::log(c"native-view-mount-failed");
            }
        }
    }

    fn clear(&mut self) {
        self.slot.set_occupied(false);
        self.document = None;
    }
}

#[derive(Clone, Copy)]
enum ComposerOrigin {
    ReviewButton,
    Conversation,
    Files,
}

pub struct Viewer {
    revision: Option<u64>,
    surface: Surface,
    conversation: Host,
    files: Host,
    selection: Option<Selection>,
    composer: Option<ComposerOrigin>,
    draft: TextEdit,
    pending: bool,
    next_attempt: u64,
    rejected: bool,
    document_error: bool,
    receipt: bool,
}

impl Viewer {
    pub fn new() -> Self {
        Self {
            revision: None,
            surface: Surface::Conversation,
            conversation: Host::new(),
            files: Host::new(),
            selection: None,
            composer: None,
            draft: TextEdit::new(""),
            pending: false,
            next_attempt: 0,
            rejected: false,
            document_error: false,
            receipt: false,
        }
    }

    pub fn open(&mut self, files: bool) {
        if self.revision.is_none() {
            self.revision = Some(NEXT_REVISION.fetch_add(1, Ordering::Relaxed));
        }
        self.surface = if files {
            Surface::Files
        } else {
            Surface::Conversation
        };
        self.load_active();
    }

    fn load_active(&mut self) {
        if let Some(revision) = self.revision {
            match self.surface {
                Surface::Conversation => self.conversation.load(self.surface, revision),
                Surface::Files => self.files.load(self.surface, revision),
            }
        }
    }

    fn select_surface(&mut self, selected: Surface) {
        self.surface = selected;
        if selected == Surface::Files {
            platform::log(c"files-requested");
        }
        self.load_active();
    }

    pub fn hold(&mut self) {
        if let Some(document) = &self.conversation.document {
            document.hold_callback();
        }
        if let Some(document) = &self.files.document {
            document.hold_callback();
        }
    }

    pub fn close(&mut self) {
        self.revision = None;
        self.conversation.clear();
        self.files.clear();
        self.selection = None;
        self.composer = None;
        self.pending = false;
        self.rejected = false;
        self.document_error = false;
        self.receipt = false;
        self.surface = Surface::Conversation;
        self.draft = TextEdit::new("");
        platform::log(c"viewer-closed");
    }

    pub fn replace(&mut self) {
        self.hold();
        self.revision = Some(NEXT_REVISION.fetch_add(1, Ordering::Relaxed));
        self.conversation.clear();
        self.files.clear();
        self.selection = None;
        self.pending = false;
        self.rejected = false;
        self.document_error = false;
        self.receipt = false;
        self.load_active();
        platform::log(c"revision-replaced");
    }

    pub fn event(&mut self, event: crate::DocumentEvent, tx: &mut Tx) -> bool {
        if self.revision != Some(event.revision) {
            if event.action == platform::DEFERRED {
                platform::log(c"stale-document-completion-rejected");
            }
            return false;
        }
        match event.action {
            platform::REPLY if self.surface == Surface::Conversation && self.composer.is_none() => {
                self.compose(ComposerOrigin::Conversation, tx);
            }
            platform::SELECTION if self.surface == Surface::Files && self.composer.is_none() => {
                let [start, end, first, last] = event.values;
                self.selection = Selection::read(start, end, first, last);
                if let Some(selection) = self.selection {
                    eprintln!("line-selection {}", selection.description());
                }
            }
            platform::CLEAR_SELECTION
                if self.surface == Surface::Files && self.composer.is_none() =>
            {
                self.selection = None;
            }
            platform::TAB_EXIT
                if self.composer.is_none() && event.source == self.surface as i32 =>
            {
                let target = if event.values[0] != 0 {
                    "review"
                } else if self.surface == Surface::Files && self.selection.is_some() {
                    "review-lines"
                } else {
                    "replace"
                };
                tx.focus(target, true);
            }
            platform::USEFUL_DIFF => platform::log(c"useful-diff"),
            platform::DOCUMENT_ERROR => {
                self.document_error = true;
                platform::log(c"document-error");
            }
            _ => return false,
        }
        true
    }

    pub fn capture(&mut self, tx: &mut Tx) {
        let doc = match self.surface {
            Surface::Conversation => &self.conversation.document,
            Surface::Files => &self.files.document,
        };
        if self.composer.is_none() {
            if let Some(document) = doc {
                document.capture();
            }
        }
        let name = if self.composer.is_some() {
            "rune-composer.png"
        } else {
            "rune-viewer.png"
        };
        crate::capture_frame::<Self>(tx, name);
    }

    pub fn open_composer(&mut self, tx: &mut Tx) {
        self.compose(ComposerOrigin::ReviewButton, tx);
    }

    fn compose(&mut self, origin: ComposerOrigin, tx: &mut Tx) {
        self.composer = Some(origin);
        self.receipt = false;
        self.rejected = false;
        tx.focus("review-draft", true);
        platform::log(c"review-opened");
    }

    fn dismiss(&mut self, tx: &mut Tx) {
        let origin = self.composer.take();
        self.pending = false;
        match origin {
            Some(ComposerOrigin::Conversation) => tx.focus("conversation-web", true),
            Some(ComposerOrigin::Files) => tx.focus("files-web", true),
            Some(ComposerOrigin::ReviewButton) => tx.focus("review", true),
            None => (),
        }
        platform::log(c"review-dismissed");
    }

    fn submit(&mut self) {
        let Some(revision) = self.revision else {
            return;
        };
        if self.pending || self.draft.text.trim().is_empty() {
            return;
        }
        self.pending = true;
        self.next_attempt += 1;
        let attempt = self.next_attempt;
        let allow = self.rejected;
        let handle = crate::with_shell(|shell| shell.viewer.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            if let Some(handle) = handle {
                handle.update_if(move |viewer, tx| {
                    if viewer.revision != Some(revision)
                        || !viewer.pending
                        || viewer.next_attempt != attempt
                    {
                        platform::log(c"stale-fixture-receipt-rejected");
                        return false;
                    }
                    viewer.pending = false;
                    viewer.rejected = !allow;
                    if allow {
                        viewer.receipt = true;
                        viewer.draft = TextEdit::new("");
                        viewer.dismiss(tx);
                        platform::log(c"fixture-review-receipt");
                    } else {
                        tx.focus("review-draft", true);
                        platform::log(c"fixture-review-rejected-draft-retained");
                    }
                    true
                });
            }
        });
    }
}

pub fn view(viewer: &Viewer, cx: &mut Cx<Viewer>) -> El {
    let palette = crate::Palette::new(cx.system_dark());
    let active = match viewer.surface {
        Surface::Conversation => el()
            .key("conversation-web")
            .native_view(&viewer.conversation.slot),
        Surface::Files => el().key("files-web").native_view(&viewer.files.slot),
    };
    let selection = viewer.selection.map(Selection::description);
    let status = if viewer.document_error {
        "Could not render the fixture document"
    } else if viewer.receipt {
        "Fixture review saved"
    } else {
        selection.as_deref().unwrap_or("")
    };

    let mut body = surface(palette)
        .child(label("Add a fixture line", 14.0, 600.0, palette.text))
        .child(
            row()
                .gap(8.0)
                .child(
                    button(
                        "conversation",
                        "Conversation",
                        palette,
                        |viewer: &mut Viewer, _| {
                            viewer.select_surface(Surface::Conversation);
                        },
                    )
                    .a11y_selected(viewer.surface == Surface::Conversation),
                )
                .child(
                    button(
                        "files",
                        "Files changed",
                        palette,
                        |viewer: &mut Viewer, _| {
                            viewer.select_surface(Surface::Files);
                        },
                    )
                    .a11y_selected(viewer.surface == Surface::Files),
                )
                .child(el().grow(1.0))
                .child(button(
                    "review",
                    "Review",
                    palette,
                    |viewer: &mut Viewer, tx| {
                        viewer.compose(ComposerOrigin::ReviewButton, tx);
                    },
                )),
        )
        .child(active.w_full().grow(1.0))
        .child(
            row()
                .gap(8.0)
                .child(
                    if viewer.surface == Surface::Files && viewer.selection.is_some() {
                        button(
                            "review-lines",
                            "Review selected lines",
                            palette,
                            |viewer: &mut Viewer, tx| {
                                viewer.compose(ComposerOrigin::Files, tx);
                            },
                        )
                    } else {
                        el()
                    },
                )
                .child(label(status, 12.5, 400.0, palette.text))
                .child(el().grow(1.0))
                .child(button(
                    "replace",
                    "Change revision",
                    palette,
                    |viewer: &mut Viewer, _| viewer.replace(),
                ))
                .child(button(
                    "close",
                    "Close",
                    palette,
                    |viewer: &mut Viewer, tx| {
                        viewer.hold();
                        tx.close_window();
                    },
                )),
        );

    if viewer.composer.is_some() {
        let error = if viewer.rejected {
            "Fixture submission failed. Your draft is still here."
        } else {
            ""
        };
        body = body.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .fill(Color::srgba_u8(0, 0, 0, 77))
                .child(
                    surface(palette)
                        .key("composer")
                        .role("dialog")
                        .label("Submit review")
                        .size(480.0, 260.0)
                        .radius(12.0)
                        .border(1.0, palette.border)
                        .modal_tx(false, Viewer::dismiss)
                        .child(label("Submit review", 15.0, 600.0, palette.text))
                        .child(
                            text_input(&viewer.draft, TextStyle::new(13.0, 400.0))
                                .key("review-draft")
                                .label("Review comment")
                                .color(palette.text)
                                .fill(palette.control)
                                .return_inserts_newline(true)
                                .w_full()
                                .h(132.0)
                                .on_edit(|viewer: &mut Viewer| &mut viewer.draft),
                        )
                        .child(label(error, 12.5, 400.0, palette.text))
                        .child(
                            row()
                                .gap(8.0)
                                .child(button("cancel", "Cancel", palette, Viewer::dismiss))
                                .child(
                                    button(
                                        "submit",
                                        if viewer.pending {
                                            "Submitting…"
                                        } else {
                                            "Submit review"
                                        },
                                        palette,
                                        |viewer: &mut Viewer, _| viewer.submit(),
                                    )
                                    .disabled(
                                        viewer.pending || viewer.draft.text.trim().is_empty(),
                                    ),
                                ),
                        ),
                ),
        );
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_both_sides_and_preserves_cross_side_order() {
        assert_eq!(
            Selection::read(3, 1, 2, 2).unwrap().description(),
            "new lines 1–3"
        );
        assert_eq!(
            Selection::read(2, 1, 1, 2).unwrap().description(),
            "old line 2 to new line 1"
        );
        assert!(Selection::read(5, 1, 1, 2).is_none());
        assert!(Selection::read(1, 1, 0, 2).is_none());
    }
}
