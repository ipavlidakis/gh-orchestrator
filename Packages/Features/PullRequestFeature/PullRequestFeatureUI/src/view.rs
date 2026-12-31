mod activity;
mod answers;
mod checks;
mod chrome;
mod close;
mod comments;
mod composer;
mod conversation;
pub mod conversation_native;
mod delete;
mod diff_settings;
mod documents;
mod drawn;
mod excerpts;
mod files;
mod menus;
mod merge;
mod merge_checks;
mod metadata;
pub mod native_diff;
mod participants;
mod picker;
mod pictures;
mod question;
mod rename;
mod reviewers;
mod scroll_bar;
mod status_header;
mod thread_bodies;

pub use picker::{
    PICKER, PICKER_RESULTS, PickerApply, PickerCancel, PickerDown, PickerToggle, PickerUp,
};

pub use close::{close_window, guard_window, quit_unless_drafting};
pub use composer::{SHEET, SheetCancel, SheetSubmit};
pub use rename::{RENAME, RenameSubmit};
pub use status_header::status_card_event;

gpui::actions!(gh_viewer, [RefreshPullRequest]);

use super::{
    commands::{change_lifecycle, commands, open_browser, update},
    document,
    host::NativeHost,
    sidebar::{Node, Sidebar},
    state::{CommentOptions, Resource, State},
};
use gh_design_system::{BackTab, Palette, Tab, live_status};
use gh_presentation::{Link, Section};
use gpui::{
    App, Context, Div, FocusHandle, MouseButton, Role, ScrollHandle, Stateful, Window, canvas, div,
    prelude::*, px,
};

/// The drawn Conversation, with the version and header that it shows.
type ShownConversation = (
    (u64, Option<conversation_native::Head>),
    gpui::Entity<conversation_native::ConversationView>,
);

pub struct Viewer {
    pub id: u64,
    pub state: State,
    host: NativeHost,
    focus: FocusHandle,
    document_focus: FocusHandle,
    footer_focus: FocusHandle,
    conversation_document: u64,
    backwards: bool,
    returning: bool,
    announced_refresh: bool,
    /// The last spoken message of a drawn viewer, which says it with a live region.
    announcement: &'static str,
    conversation_sent: Option<((u64, u64, bool), serde_json::Value)>,
    /// The Conversation that the viewer draws itself, and the version that it shows.
    conversation_view: Option<ShownConversation>,
    pub sidebar: Sidebar,
    sidebar_scroll: ScrollHandle,
    file_filter: Option<files::FileFilter>,
    file_sidebar_width: f32,
    file_sidebar_drag_offset: Option<f32>,
    inspector_scroll: ScrollHandle,
    reveal_file: bool,
    show_sidebar: bool,
    show_all_checks: bool,
    picker: picker::PickerView,
    checks_scroll: ScrollHandle,
    merge: merge::MergeView,
    pub comment_options: CommentOptions,
    sheet: Option<composer::Sheet>,
    rename: Option<rename::Rename>,
    question: Option<close::Question>,
    delete_question: Option<delete::DeleteQuestion>,
    comments_scroll: ScrollHandle,
    excerpts: excerpts::Excerpts,
    /// The requested pictures of accounts.
    avatars: pictures::Pictures,
    /// The pictures of the bodies.
    shots: std::rc::Rc<pictures::Shots>,
    /// A refused picture has made the viewer read once again.
    reread: bool,
    style: &'static str,
    pub native_diff: Option<gpui::Entity<native_diff::NativeDiff>>,
}

impl Viewer {
    pub fn new(
        id: u64,
        state: State,
        focus: FocusHandle,
        document_focus: FocusHandle,
        footer_focus: FocusHandle,
        host: NativeHost,
    ) -> Self {
        Self {
            id,
            state,
            host,
            focus,
            document_focus,
            footer_focus,
            conversation_document: 1,
            backwards: false,
            returning: false,
            announced_refresh: false,
            announcement: "",
            conversation_sent: None,
            conversation_view: None,
            sidebar: Sidebar::default(),
            sidebar_scroll: ScrollHandle::new(),
            file_filter: None,
            file_sidebar_width: files::DEFAULT_SIDEBAR_WIDTH,
            file_sidebar_drag_offset: None,
            inspector_scroll: ScrollHandle::new(),
            reveal_file: false,
            show_sidebar: true,
            show_all_checks: false,
            picker: Default::default(),
            checks_scroll: ScrollHandle::new(),
            merge: Default::default(),
            comment_options: Default::default(),
            sheet: None,
            rename: None,
            question: None,
            delete_question: None,
            comments_scroll: ScrollHandle::new(),
            excerpts: Default::default(),
            avatars: Default::default(),
            shots: std::rc::Rc::new(pictures::Shots::new(id, host.load_image)),
            reread: false,
            style: "unified",
            native_diff: None,
        }
    }

    pub fn install_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        // GPUI keeps a decoded picture until it is removed.
        cx.on_release(|view, cx| view.shots.release(cx)).detach();
        cx.on_focus(&self.document_focus, window, |view, window, _| {
            if !view.returning {
                (view.host.focus)(window, view.id, view.section_number(), view.backwards);
            }
        })
        .detach();
        cx.on_focus(&self.footer_focus, window, |view, _, _| {
            if !view.returning {
                (view.host.focus_footer)(view.id, view.backwards);
            }
        })
        .detach();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        (self.host.focus_native)(window);
        gh_design_system::focus_first(&self.focus, window, cx);
    }

    pub fn return_focus(
        &mut self,
        backwards: bool,
        footer: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.returning = true;
        self.backwards = backwards;
        let focus = if footer {
            &self.footer_focus
        } else {
            &self.document_focus
        };
        window.focus(focus, cx);
        if backwards {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        self.returning = false;
    }

    pub fn present(&mut self, link: Link, cx: &mut Context<Self>) {
        self.state.present(link);
        cx.notify();
    }

    pub fn resolve_link(&mut self) -> Option<String> {
        let navigation = self.state.navigation;
        let fallback = self.state.resolve(self.host.digest);
        if self.state.navigation != navigation
            && let Some(file) = &self.state.selected
        {
            self.sidebar.reveal_link(&file.path);
            self.reveal_file = true;
            self.sidebar.visible_file = Some(file.path.clone());
        }
        fallback
    }

    pub fn follow_visible_file(&mut self, path: &str) -> bool {
        if self.sidebar.follow_visible(path) {
            self.reveal_file = true;
            return true;
        }
        false
    }

    pub fn shows_file_sidebar(&self) -> bool {
        self.state.section == Section::Files && self.show_sidebar
    }

    pub fn accepts(&self, section: i32, generation: u64) -> bool {
        self.section_number() == section
            && match section {
                0 => self.conversation_document == generation,
                1 => self.state.file_document == generation,
                _ => false,
            }
    }

    fn section_number(&self) -> i32 {
        match self.state.section {
            Section::Conversation => 0,
            Section::Files => 1,
            Section::Checks | Section::Comments | Section::Merge => -1,
        }
    }

    pub fn refresh(&mut self) {
        if self.state.renderer_error.is_some() {
            // The page can be the one that stopped behind another section.
            self.conversation_document += 1;
            self.conversation_sent = None;
        }
        self.state.refresh_window();
    }
}

impl gpui::Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shots.free(window, cx);
        self.shots.next_frame();
        let (_, solid) = (commands(cx).appearance)();
        let p = Palette::for_window(window.appearance(), solid);
        if self.state.section == Section::Files {
            self.sidebar.refresh(
                &self.state.files.rows,
                self.state.file_data_epoch,
                commands(cx).compare_names,
            );
        }
        if !self.shows_file_sidebar() {
            self.file_sidebar_drag_offset = None;
            (self.host.hide_file_footer)(self.id);
        }
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        self.follow_picker(window, cx);
        let refreshing = self.state.refreshing();
        if refreshing != self.announced_refresh {
            self.announced_refresh = refreshing;
            self.announcement = if refreshing {
                "Refreshing the pull request"
            } else if self.state.refresh_failed() {
                "Some of the pull request could not be refreshed"
            } else {
                "Pull request refreshed"
            };
            (self.host.announce)(self.announcement);
        }
        if !self.host.pages {
            self.send_documents(window, dark, p);
        }
        (self.host.review_sheet)(self.id, &crate::sheet::sheet(&self.state));
        self.sync_sheet(window, cx);
        self.sync_delete_question(window, cx);
        self.sync_rename(window, cx);
        // The native tab bar lies below the toolbar, and above it in full screen.
        let tabs = (self.host.tab_bar_height)(window);
        let gap = (tabs > 0.).then(|| div().h(px(tabs)).flex_none());
        let (above, below) = match window.is_fullscreen() {
            true => (gap, None),
            false => (None, gap),
        };
        let mut body = gh_design_system::column()
            .size_full()
            .gap_0()
            .text_color(p.foreground)
            .children(above)
            .child(self.toolbar(p, window.viewport_size().width < px(1000.)))
            .children(below)
            .child(self.status(p))
            .child(gh_design_system::menu_layer());
        match self.state.section {
            Section::Conversation => {
                // A drawn page covers no native document of another section.
                if self.host.pages {
                    (self.host.layout)(window, self.id, -1, Default::default());
                }
                self.request_avatars();
                self.tint_picker(p);
                let conversation = self.conversation_body(p, cx);
                self.sync_answers(cx);
                let document = gh_design_system::column()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .gap_0()
                    .child(conversation)
                    .children(self.conversation_controls(p));
                let mut split = div().flex().flex_1().min_h_0().child(document);
                if self.show_sidebar {
                    split = split.child(self.conversation_sidebar(p));
                }
                body = body.child(split);
            }
            Section::Checks => {
                (self.host.layout)(window, self.id, -1, Default::default());
                let mut split = div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.checks_panel(p, cx));
                if self.show_sidebar {
                    split = split.child(self.checks_sidebar(p));
                }
                body = body.child(split);
            }
            Section::Comments | Section::Merge => {
                (self.host.layout)(window, self.id, -1, Default::default());
                let panel = if self.state.section == Section::Merge {
                    self.merge_panel(p, cx).into_any_element()
                } else {
                    self.request_comment_avatars();
                    self.comments_panel(p).into_any_element()
                };
                body = body.child(div().flex().flex_1().min_h_0().child(panel));
            }
            Section::Files => {
                let mut split = div().flex().flex_1().min_h_0();
                if self.show_sidebar {
                    self.mount_file_filter(window, cx);
                    let width = files::sidebar_width(window, self.file_sidebar_width);
                    split = split
                        .child(self.file_tree(p, width))
                        .child(self.file_divider(p, width, cx));
                }
                (self.host.layout)(window, self.id, -1, Default::default());
                let diff = self.native_document(cx);
                split = split.child(div().flex_1().min_w_0().min_h_0().child(diff));
                body = body.child(split);
            }
        }
        // macOS speaks through its host. A drawn viewer has a line that draws
        // nothing and that the screen reader reads when it changes.
        if self.host.drawn && !self.announcement.is_empty() {
            body = body.child(live_status(
                "viewer-announcement",
                self.announcement,
                div().absolute().size_0(),
            ));
        }
        let page = body
            .relative()
            .children(self.sheet_overlay(p, cx))
            .children(self.delete_overlay(p, cx))
            .children(self.rename_overlay(p))
            .children(self.question_overlay(p, cx))
            .id("viewer-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::scroll_keys))
            .font_family(gh_design_system::family::sans())
            .on_mouse_move(cx.listener(Self::drag_file_divider))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| {
                    view.file_sidebar_drag_offset = None;
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, _| {
                    view.file_sidebar_drag_offset = None;
                }),
            )
            .on_action(cx.listener(|viewer, _: &RefreshPullRequest, _, cx| {
                let id = viewer.id;
                cx.defer(move |cx| update(id, cx, Self::refresh));
            }))
            .on_action(cx.listener(|viewer, _: &Tab, window, cx| {
                viewer.backwards = false;
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|viewer, _: &BackTab, window, cx| {
                viewer.backwards = true;
                window.focus_prev(cx);
            }))
            .into_any_element();
        (self.host.frame)(page, self.state.window_title().into(), window)
    }
}

/// The mark of a change that is on its way. It stands still while GitHub has yet
/// to confirm the change, so that the window does not draw all the time.
fn write_progress(
    id: impl Into<gpui::ElementId>,
    name: impl Into<gpui::SharedString>,
    unconfirmed: bool,
    p: Palette,
) -> gpui::AnyElement {
    if !unconfirmed {
        return gh_design_system::spinner(id, name, p).into_any_element();
    }
    div()
        .id(id)
        .role(Role::Image)
        .aria_label("GitHub has yet to confirm this change")
        .flex_none()
        .child(gh_design_system::icon("clock", p.secondary))
        .into_any_element()
}

fn focus_conversation(id: u64, target: &str, cx: &mut App) {
    update(id, cx, |view| view.state.focus_comment(target.to_owned()));
}
