use super::{
    document, native, open_browser,
    sidebar::{Node, Sidebar},
    state::{Resource, State},
    update,
};
use crate::platform;
use gh_design_system::{
    BackTab, Palette, Sidebar as SidebarSurface, Tab, Toolbar, WindowChrome, typography,
};
use gh_rust_frontend::viewer::{Link, Section};
use gpui::{
    App, Context, Div, FocusHandle, Role, ScrollHandle, Stateful, Window, canvas, div, prelude::*,
    px,
};

pub(super) struct Viewer {
    pub id: u64,
    pub state: State,
    focus: FocusHandle,
    document_focus: FocusHandle,
    footer_focus: FocusHandle,
    conversation_document: u64,
    backwards: bool,
    returning: bool,
    conversation_sent: Option<(u64, u64, bool)>,
    files_sent: Option<FilesSent>,
    pub sidebar: Sidebar,
    sidebar_scroll: ScrollHandle,
    reveal_file: bool,
    reviews_expanded: bool,
    threads_expanded: bool,
    show_sidebar: bool,
    show_all_checks: bool,
    style: &'static str,
    wraps: bool,
}

#[derive(Clone, Copy)]
struct FilesSent {
    stamp: (u64, u64, u64, u64, bool, bool),
    data_epochs: (u64, u64),
    files: usize,
    patches: usize,
}

fn files_stamp(state: &State, sidebar_epoch: u64, dark: bool) -> (u64, u64, u64, u64, bool, bool) {
    (
        state.file_document,
        state.files_version,
        state.navigation,
        sidebar_epoch,
        dark,
        document::can_comment(state),
    )
}

impl Viewer {
    pub fn new(
        id: u64,
        state: State,
        focus: FocusHandle,
        document_focus: FocusHandle,
        footer_focus: FocusHandle,
    ) -> Self {
        Self {
            id,
            state,
            focus,
            document_focus,
            footer_focus,
            conversation_document: 1,
            backwards: false,
            returning: false,
            conversation_sent: None,
            files_sent: None,
            sidebar: Sidebar::default(),
            sidebar_scroll: ScrollHandle::new(),
            reveal_file: false,
            reviews_expanded: true,
            threads_expanded: true,
            show_sidebar: true,
            show_all_checks: false,
            style: "unified",
            wraps: false,
        }
    }

    pub fn install_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_focus(&self.document_focus, window, |view, window, _| {
            if !view.returning {
                native::focus(window, view.id, view.section_number(), view.backwards);
            }
        })
        .detach();
        cx.on_focus(&self.footer_focus, window, |view, _, _| {
            if !view.returning {
                native::focus_footer(view.id, view.backwards);
            }
        })
        .detach();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        native::focus_native(window);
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
        let fallback = self.state.resolve(native::digest);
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
            Section::Checks => -1,
        }
    }

    fn refresh(&mut self) {
        if self.state.renderer_error.is_some() {
            match self.state.section {
                Section::Conversation => {
                    self.conversation_document += 1;
                    self.conversation_sent = None;
                }
                Section::Files => {
                    self.state.file_document += 1;
                    self.files_sent = None;
                }
                Section::Checks => {}
            }
        }
        self.state.refresh();
    }

    fn toolbar(&self, p: Palette, compact: bool) -> impl IntoElement {
        let id = self.id;
        let toolbar_control =
            |button: Stateful<Div>| button.occlude().when(compact, |button| button.px_1());
        let mut toolbar = Toolbar::row(p).when(compact, |row| row.gap_1());
        if self.state.section != Section::Checks {
            toolbar = toolbar.child(toolbar_control(gh_design_system::toggled(
                gh_design_system::control("viewer-sidebar", "Sidebar", p, move |cx| {
                    update(id, cx, |view| {
                        view.show_sidebar = !view.show_sidebar;
                        view.reveal_file |= view.shows_file_sidebar();
                    });
                }),
                self.show_sidebar,
                Role::Button,
            )));
        }
        let status = self.state.summary.as_ref().map(|summary| {
            if summary.is_draft {
                ("Draft", p.secondary)
            } else {
                match summary.state.as_str() {
                    "OPEN" => ("Open", p.success),
                    "MERGED" => ("Merged", p.accent),
                    "CLOSED" => ("Closed", p.danger),
                    _ => ("Pull request", p.secondary),
                }
            }
        });
        toolbar = toolbar
            .children(status.map(|(status, color)| gh_design_system::chip(status, color)))
            .child(
                WindowChrome::title(
                    format!(
                        "{} #{}",
                        self.state.link.address.repository.full_name(),
                        self.state.link.address.number
                    ),
                    p,
                )
                .flex_1(),
            );
        let mut sections = gh_design_system::row().gap_1().flex_none();
        for (element, text, section) in [
            ("viewer-conversation", "Conversation", Section::Conversation),
            ("viewer-checks", "Checks", Section::Checks),
            ("viewer-files", "Files changed", Section::Files),
        ] {
            let selected = section == self.state.section;
            let mut button = gh_design_system::toggled(
                gh_design_system::control(element, text, p, move |cx| {
                    update(id, cx, |view| {
                        view.state.select_section(section);
                    });
                }),
                selected,
                Role::Tab,
            );
            if selected {
                button = button.bg(p.accent.opacity(0.13));
            }
            sections = sections.child(toolbar_control(button));
        }
        let url = self.state.link.github_url(self.state.section);
        let mut actions = gh_design_system::row()
            .gap_2()
            .when(compact, |row| row.gap_1())
            .flex_none()
            .child(toolbar_control(gh_design_system::control(
                "viewer-refresh",
                "Refresh",
                p,
                move |cx| update(id, cx, Self::refresh),
            )))
            .child(toolbar_control(gh_design_system::control(
                "viewer-browser",
                "Open GitHub",
                p,
                move |cx| open_browser(&url, cx),
            )));
        if self.state.section == Section::Files {
            let style = if self.style == "split" {
                "Unified diff"
            } else {
                "Split diff"
            };
            actions = actions
                .child(toolbar_control(gh_design_system::control(
                    "viewer-diff-style",
                    style,
                    p,
                    move |cx| {
                        update(id, cx, |view| {
                            view.style = if view.style == "split" {
                                "unified"
                            } else {
                                "split"
                            };
                            view.state.files_version += 1;
                        });
                    },
                )))
                .child(toolbar_control(gh_design_system::toggled(
                    gh_design_system::control("viewer-wrap", "Wrap lines", p, move |cx| {
                        update(id, cx, |view| {
                            view.wraps = !view.wraps;
                            view.state.files_version += 1;
                        });
                    }),
                    self.wraps,
                    Role::Button,
                )));
        }
        if self.state.section != Section::Checks
            && (self.state.writes.formal.revision.is_some()
                || (self.state.review_revision().is_some()
                    && self.state.review_allowed(super::review::Event::Comment)))
            && self.state.writes.phase().is_none()
        {
            actions = actions.child(toolbar_control(gh_design_system::control(
                "viewer-review",
                "Review…",
                p,
                move |cx| {
                    super::review_flow::open_review(id, cx);
                },
            )));
        }
        toolbar.child(sections).child(actions)
    }

    fn doc_panel(&self, p: Palette) -> Div {
        let id = self.id;
        let section = self.section_number();
        let label = if section == 0 {
            "Pull request summary and activity"
        } else {
            "Pull request file diffs"
        };
        div().flex_1().min_w_0().min_h_0().bg(p.content).child(
            div()
                .id("viewer-document")
                .track_focus(&self.document_focus)
                .tab_stop(true)
                .role(Role::Group)
                .aria_label(label)
                .size_full()
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            native::layout(window, id, section, bounds);
                        },
                    )
                    .size_full(),
                ),
        )
    }

    fn status(&self, p: Palette) -> Div {
        let resources = match self.state.section {
            Section::Conversation => {
                &[Resource::Summary, Resource::Activity, Resource::Threads][..]
            }
            Section::Checks => &[Resource::Checks][..],
            Section::Files => &[Resource::Files, Resource::FileThreads, Resource::Patch][..],
        };
        let mut statuses = Vec::new();
        for resource in resources {
            if let Some(error) = self.state.errors.get(resource) {
                statuses.push(gh_design_system::label(
                    error.clone(),
                    typography::METADATA,
                    p.danger,
                ));
            } else if self.state.loading(resource) {
                let text = match resource {
                    Resource::Summary => "Loading pull request…",
                    Resource::Activity => "Loading activity…",
                    Resource::Threads | Resource::FileThreads => "Loading threads…",
                    Resource::Checks => "Loading checks…",
                    Resource::Files => "Loading changed files…",
                    Resource::Patch => "Loading diff…",
                    Resource::Replies(_) | Resource::FileReplies(_) => "Loading replies…",
                };
                statuses.push(gh_design_system::label(
                    text,
                    typography::METADATA,
                    p.secondary,
                ));
            }
        }
        if let Some(error) = &self.state.renderer_error {
            statuses.push(gh_design_system::label(
                error.clone(),
                typography::METADATA,
                p.danger,
            ));
        }
        if self.state.writes.composer.is_none() {
            if let Some(message) = &self.state.writes.message {
                let mut status = gh_design_system::row()
                    .gap_2()
                    .child(gh_design_system::label(
                        message.clone(),
                        typography::METADATA,
                        p.secondary,
                    ));
                if self.state.writes.phase() == Some(super::review::Phase::Uncertain) {
                    let id = self.id;
                    status = status.child(gh_design_system::control(
                        "viewer-review-confirm",
                        "Check on GitHub…",
                        p,
                        move |cx| {
                            super::review_flow::resume(id, cx);
                        },
                    ));
                }
                if let Some(url) = self.state.writes.posted_url.clone() {
                    status = status.child(gh_design_system::control(
                        "viewer-review-posted",
                        "Open on GitHub",
                        p,
                        move |cx| {
                            open_browser(&url, cx);
                        },
                    ));
                }
                statuses.push(status);
            } else if self.state.writes.phase() == Some(super::review::Phase::Sending) {
                statuses.push(gh_design_system::label(
                    "Sending to GitHub…",
                    typography::METADATA,
                    p.secondary,
                ));
            }
        }
        if statuses.is_empty() {
            div()
        } else {
            gh_design_system::row()
                .bg(p.content)
                .flex_wrap()
                .px_4()
                .py_1()
                .children(statuses)
        }
    }

    fn conversation_sidebar(&self, p: Palette) -> impl IntoElement {
        let id = self.id;
        let mut content = gh_design_system::column().p_4();
        if let Some(summary) = &self.state.summary {
            content = content
                .child(gh_design_system::label(
                    "Changes",
                    typography::SECTION_TITLE,
                    p.secondary,
                ))
                .child(
                    gh_design_system::row()
                        .child(gh_design_system::label(
                            format!("+{}", summary.additions),
                            typography::TOOLBAR_TITLE,
                            p.success,
                        ))
                        .child(gh_design_system::label(
                            format!("−{}", summary.deletions),
                            typography::TOOLBAR_TITLE,
                            p.danger,
                        ))
                        .children(summary.changed_files.map(|count| {
                            gh_design_system::label(
                                format!("{count} files"),
                                typography::TOOLBAR_TITLE,
                                p.foreground,
                            )
                        })),
                );
        }
        content = content
            .child(self.reviews_inspector(p))
            .child(self.threads_inspector(p))
            .child(gh_design_system::label(
                "Checks",
                typography::SECTION_TITLE,
                p.secondary,
            ))
            .child(gh_design_system::control(
                "viewer-show-checks",
                "View checks",
                p,
                move |cx| update(id, cx, |view| view.state.select_section(Section::Checks)),
            ));
        if let Some(summary) = &self.state.summary {
            content = content.child(gh_design_system::label(
                "Merge status",
                typography::SECTION_TITLE,
                p.secondary,
            ));
            content = content.child(gh_design_system::label(
                match summary.mergeable.as_str() {
                    "CONFLICTING" => "Merge conflicts",
                    "MERGEABLE" => "No merge conflicts",
                    _ => "Checking merge status",
                },
                typography::TOOLBAR_TITLE,
                p.foreground,
            ));
            if summary.mergeable == "CONFLICTING" {
                let url = format!(
                    "{}/conflicts",
                    self.state.link.canonical_url(Section::Conversation)
                );
                content = content.child(gh_design_system::control(
                    "viewer-conflicts",
                    "Resolve conflicts on GitHub",
                    p,
                    move |cx| open_browser(&url, cx),
                ));
            }
        }
        SidebarSurface::surface(p, 320.)
            .id("viewer-inspector")
            .border_l_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .child(content)
    }

    fn reviews_inspector(&self, p: Palette) -> Div {
        let id = self.id;
        let mut group = gh_design_system::column().gap_1().child(
            gh_design_system::control("viewer-inspector-reviews", "Reviews", p, move |cx| {
                update(id, cx, |view| {
                    view.reviews_expanded = !view.reviews_expanded
                });
            })
            .justify_start()
            .aria_expanded(self.reviews_expanded),
        );
        if !self.reviews_expanded {
            return group;
        }
        let summary = self.state.summary.as_ref();
        if let Some(decision) = summary.and_then(|summary| summary.review_decision.as_deref()) {
            let text = match decision {
                "APPROVED" => "Approved",
                "CHANGES_REQUESTED" => "Changes requested",
                "REVIEW_REQUIRED" => "Review required",
                _ => "No review decision",
            };
            group = group.child(gh_design_system::label(
                text,
                typography::METADATA,
                p.secondary,
            ));
        }
        let requests = summary.and_then(|summary| summary.review_requests.as_ref());
        let pr = self.state.link.canonical_url(Section::Conversation);
        for request in requests.into_iter().flat_map(|page| &page.nodes) {
            let Some(reviewer) = &request.requested_reviewer else {
                continue;
            };
            if reviewer.kind.as_deref() == Some("Team") {
                let url = pr.clone();
                group = group.child(
                    gh_design_system::control(
                        gpui::SharedString::from(format!("viewer-request:{}", request.id)),
                        "Team review requested",
                        p,
                        move |cx| open_browser(&url, cx),
                    )
                    .justify_start(),
                );
            } else if let Some(login) = &reviewer.login {
                group = group.child(
                    gh_design_system::row()
                        .gap_2()
                        .justify_between()
                        .child(
                            gh_design_system::label(
                                login.clone(),
                                typography::TOOLBAR_TITLE,
                                p.foreground,
                            )
                            .truncate(),
                        )
                        .child(gh_design_system::label(
                            "Requested",
                            typography::METADATA,
                            p.secondary,
                        )),
                );
            }
        }
        if requests.is_some_and(|page| page.page_info.has_next_page) {
            group = group.child(gh_design_system::control(
                "viewer-more-reviewers",
                "More reviewers on GitHub",
                p,
                move |cx| open_browser(&pr, cx),
            ));
        }
        let reviews = super::inspector::latest_reviews(&self.state.activity.rows, requests);
        if reviews.is_empty() && requests.is_none_or(|page| page.nodes.is_empty()) {
            group = group.child(gh_design_system::label(
                "No loaded reviews",
                typography::METADATA,
                p.secondary,
            ));
        }
        for review in reviews {
            let author = review
                .author
                .as_ref()
                .map_or("Deleted user", |actor| actor.login.as_str());
            let (status, color) = match review.state.as_deref() {
                Some("APPROVED") => ("Approved", p.success),
                Some("CHANGES_REQUESTED") => ("Changes requested", p.danger),
                Some("DISMISSED") => ("Dismissed", p.secondary),
                _ => ("Reviewed", p.secondary),
            };
            let target = review.id.clone();
            group = group.child(
                gh_design_system::control(
                    gpui::SharedString::from(format!("viewer-inspector-review:{target}")),
                    author.to_owned(),
                    p,
                    move |cx| focus_conversation(id, &target, cx),
                )
                .justify_between()
                .gap_1()
                .aria_label(format!("Go to {author}'s review. {status}"))
                .child(gh_design_system::label(status, typography::CAPTION, color)),
            );
        }
        group
    }

    fn threads_inspector(&self, p: Palette) -> Div {
        let id = self.id;
        let mut group = gh_design_system::column().gap_1().child(
            gh_design_system::control("viewer-inspector-threads", "Threads", p, move |cx| {
                update(id, cx, |view| {
                    view.threads_expanded = !view.threads_expanded
                });
            })
            .justify_start()
            .aria_expanded(self.threads_expanded),
        );
        if !self.threads_expanded {
            return group;
        }
        if self.state.threads.rows.is_empty() {
            return group.child(gh_design_system::label(
                "No loaded review threads",
                typography::METADATA,
                p.secondary,
            ));
        }
        for thread in &self.state.threads.rows {
            let Some(comment) = self
                .state
                .replies
                .get(&thread.id)
                .and_then(|list| list.rows.first())
            else {
                continue;
            };
            let status = if thread.is_outdated {
                "Outdated"
            } else if thread.is_resolved {
                "Resolved"
            } else {
                "Open"
            };
            let title = comment
                .body
                .lines()
                .next()
                .filter(|line| !line.trim().is_empty())
                .unwrap_or(&thread.path);
            let title = native::thread_title(title);
            let target = comment.id.clone();
            group = group.child(
                gh_design_system::control(
                    gpui::SharedString::from(format!("viewer-inspector-thread:{}", thread.id)),
                    title,
                    p,
                    move |cx| focus_conversation(id, &target, cx),
                )
                .flex_col()
                .items_start()
                .py_1()
                .truncate()
                .aria_label(format!(
                    "Go to {} thread in {}",
                    status.to_lowercase(),
                    thread.path
                ))
                .child(
                    gh_design_system::label(
                        format!("{status} · {}", thread.path),
                        typography::CAPTION,
                        p.secondary,
                    )
                    .truncate(),
                ),
            );
        }
        group
    }

    fn conversation_controls(&self, p: Palette) -> Div {
        let id = self.id;
        let url = self.state.link.canonical_url(Section::Conversation);
        let mut controls = gh_design_system::row()
            .px_4()
            .py_2()
            .child(gh_design_system::control(
                "viewer-comment-browser",
                "New comment on GitHub",
                p,
                move |cx| open_browser(&url, cx),
            ));
        if self.state.activity.paging.next.is_some()
            || self.state.errors.contains_key(&Resource::Activity)
        {
            controls = controls.child(gh_design_system::control(
                "viewer-more-activity",
                "Load activity",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::Activity)),
            ));
        }
        if self.state.threads.paging.next.is_some()
            || self.state.errors.contains_key(&Resource::Threads)
        {
            controls = controls.child(gh_design_system::control(
                "viewer-more-threads",
                "Load threads",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::Threads)),
            ));
        }
        if let Some((thread, _)) =
            self.state
                .errors
                .iter()
                .find_map(|(resource, error)| match resource {
                    Resource::Replies(thread) => Some((thread.clone(), error)),
                    _ => None,
                })
        {
            controls = controls.child(gh_design_system::control(
                "viewer-retry-replies",
                "Retry replies",
                p,
                move |cx| {
                    let thread = thread.clone();
                    update(id, cx, |view| view.state.next(Resource::Replies(thread)));
                },
            ));
        }
        controls
    }

    fn checks_panel(&self, p: Palette) -> impl IntoElement {
        let id = self.id;
        let mut content = gh_design_system::column()
            .p_5()
            .gap_3()
            .max_w(px(840.))
            .w_full()
            .child(gh_design_system::label(
                "Checks",
                typography::DISPLAY_TITLE,
                p.foreground,
            ))
            .children(self.state.checks.head.as_ref().map(|head| {
                gh_design_system::label(
                    format!("Commit {}", head.chars().take(7).collect::<String>()),
                    typography::METADATA,
                    p.secondary,
                )
            }));
        let checks = &self.state.checks.rows;
        if let Some(state) = self.state.checks.rollup_state.as_deref() {
            let verdict = gh_rust_frontend::checks::CheckStatus::from_github(state, None);
            content = content.child(crate::checks::status_line(
                verdict,
                format!("Combined checks · {}", verdict.label()),
                p,
            ));
        } else if checks.paging.loaded && checks.rows.is_empty() && checks.paging.next.is_none() {
            content = content.child(gh_design_system::label(
                "No checks reported",
                typography::SECTION_TITLE,
                p.secondary,
            ));
        } else if checks.paging.loaded {
            content = content.child(gh_design_system::label(
                "Combined verdict unavailable",
                typography::BODY,
                p.secondary,
            ));
        }
        if checks.paging.next.is_some() {
            content = content.child(crate::checks::incomplete(p));
        }
        if self.state.loading(&Resource::Checks) {
            let text = if checks.paging.loaded {
                "Updating checks…"
            } else {
                "Loading checks…"
            };
            content = content.child(gh_design_system::label(text, typography::BODY, p.secondary));
        }
        if let Some(error) = self.state.errors.get(&Resource::Checks) {
            if checks.paging.loaded {
                content = content.child(crate::checks::stale(p));
            }
            content = content
                .child(gh_design_system::label(
                    error.clone(),
                    typography::BODY,
                    p.warning,
                ))
                .child(gh_design_system::control(
                    "viewer-retry-checks",
                    "Refresh checks",
                    p,
                    move |cx| {
                        update(id, cx, |view| view.state.refresh());
                    },
                ));
        }
        let visible = if self.show_all_checks {
            checks.rows.len()
        } else {
            checks.rows.len().min(4)
        };
        for (index, check) in checks.rows.iter().take(visible).enumerate() {
            content = content.child(super::actions::row(&self.state, check, index, id, p));
        }
        if checks.rows.len() > 4 {
            content = content.child(gh_design_system::control(
                "viewer-check-disclosure",
                if self.show_all_checks {
                    "Show fewer checks"
                } else {
                    "Show more checks"
                },
                p,
                move |cx| update(id, cx, |view| view.show_all_checks = !view.show_all_checks),
            ));
        }
        if checks.paging.next.is_some() {
            content = content.child(gh_design_system::control(
                "viewer-more-checks",
                "Load more checks",
                p,
                move |cx| {
                    update(id, cx, |view| {
                        view.show_all_checks = true;
                        view.state.next(Resource::Checks);
                    })
                },
            ));
        }
        div()
            .id("viewer-checks-panel")
            .bg(p.content)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(div().flex().justify_center().child(content))
    }

    fn file_tree(&mut self, p: Palette) -> impl IntoElement {
        let id = self.id;
        let mut sidebar = gh_design_system::column()
            .p_3()
            .gap_1()
            .child(gh_design_system::label(
                format!(
                    "{} of {} files · {} viewed",
                    self.sidebar.paths.len(),
                    self.state.changed_files,
                    self.sidebar.viewed
                ),
                typography::TOOLBAR_TITLE,
                p.secondary,
            ));
        let visible = self
            .sidebar
            .visible_file
            .as_deref()
            .or_else(|| self.state.selected.as_ref().map(|file| file.path.as_str()));
        let mut rows = Vec::new();
        let mut visible_index = None;
        self.tree_rows(
            &mut rows,
            &self.sidebar.tree,
            0,
            p,
            visible,
            &mut visible_index,
        );
        sidebar = sidebar.children(rows);
        if std::mem::take(&mut self.reveal_file)
            && let Some(index) = visible_index
        {
            self.sidebar_scroll.scroll_to_item(index + 1);
        }
        if self.sidebar.paths.is_empty() && !self.state.files.rows.is_empty() {
            sidebar = sidebar.child(gh_design_system::label(
                "No matching files",
                typography::METADATA,
                p.secondary,
            ));
        }
        if let Some(selection) = &self.state.selected {
            let url = native::digest(&selection.path).map_or_else(
                || self.state.link.canonical_url(Section::Files),
                |digest| self.state.link.github_file_url(&digest),
            );
            sidebar = sidebar.child(gh_design_system::control(
                "viewer-viewed-browser",
                "Manage viewed on GitHub",
                p,
                move |cx| open_browser(&url, cx),
            ));
        }
        if self.state.files.paging.next.is_some() {
            sidebar = sidebar.child(gh_design_system::control(
                "viewer-more-files",
                "Load more files",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::Files)),
            ));
        }
        if self.state.file_threads.paging.next.is_some()
            || self.state.errors.contains_key(&Resource::FileThreads)
        {
            sidebar = sidebar.child(gh_design_system::control(
                "viewer-file-threads",
                "Load more review threads",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::FileThreads)),
            ));
        }
        let controls = serde_json::to_value(self.sidebar.controls()).unwrap_or_default();
        SidebarSurface::surface(p, 260.)
            .border_r_1()
            .border_color(p.border)
            .child(
                sidebar
                    .id(("viewer-file-tree", self.sidebar.epoch()))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll),
            )
            .child(
                div()
                    .id("viewer-file-footer")
                    .track_focus(&self.footer_focus)
                    .tab_stop(true)
                    .h(px(48.))
                    .flex_none()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), _, _| {
                                native::layout_file_footer(id, bounds, &controls);
                            },
                        )
                        .size_full(),
                    ),
            )
    }

    fn tree_rows(
        &self,
        rows: &mut Vec<Stateful<Div>>,
        nodes: &[Node],
        depth: usize,
        p: Palette,
        visible: Option<&str>,
        visible_index: &mut Option<usize>,
    ) {
        let id = self.id;
        let row_palette = Palette {
            border: p.foreground.opacity(0.),
            ..p
        };
        for node in nodes {
            let row = match node {
                Node::Folder {
                    chain,
                    name,
                    children,
                } => {
                    let expanded = self.sidebar.expanded(chain);
                    let title = format!("{}  {name}", if expanded { "⌄" } else { "›" });
                    let key = gpui::SharedString::from(format!("viewer-folder:{}", chain[0]));
                    let target = chain.clone();
                    rows.push(
                        gh_design_system::control(key, title, row_palette, move |cx| {
                            update(id, cx, |view| view.sidebar.toggle(&target));
                        })
                        .aria_label(name.clone())
                        .aria_expanded(expanded)
                        .ml(px(depth as f32 * 12.))
                        .min_h(px(22.))
                        .justify_start()
                        .truncate(),
                    );
                    if expanded {
                        self.tree_rows(rows, children, depth + 1, p, visible, visible_index);
                    }
                    continue;
                }
                Node::File(index) => &self.state.files.rows[*index],
            };
            let path = row.path.clone();
            let viewed = row.viewer_viewed_state == "VIEWED";
            let name = path.rsplit('/').next().unwrap_or(&path);
            let name = gpui::SharedString::from(name.to_owned());
            let selected = visible == Some(path.as_str());
            if selected {
                *visible_index = Some(rows.len());
            }
            let key = gpui::SharedString::from(format!("viewer-file:{path}"));
            let mut button = gh_design_system::control(key, name, row_palette, move |cx| {
                update(id, cx, |view| {
                    view.follow_visible_file(&path);
                    view.state.focus_file(path.clone());
                });
            })
            .aria_selected(selected)
            .aria_value(if viewed { "Viewed" } else { "Unviewed" })
            .ml(px(depth as f32 * 12.))
            .min_h(px(22.))
            .justify_between()
            .gap_1()
            .truncate()
            .children(
                viewed
                    .then(|| gh_design_system::icon("eye.fill", p.foreground))
                    .flatten(),
            );
            if selected {
                button = button.bg(p.accent.opacity(0.13));
            }
            rows.push(button);
        }
    }

    fn send_documents(&mut self, window: &Window) {
        if let Some(sent) = self.files_sent
            && sent.stamp.0 != self.state.file_document
        {
            native::retire_file_document(self.id, sent.stamp.0);
            self.files_sent = None;
            self.sidebar.visible_file = None;
        }
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        match self.state.section {
            Section::Conversation => {
                let stamp = (
                    self.state.conversation_version,
                    self.state.comment_navigation,
                    dark,
                );
                if self.conversation_sent != Some(stamp) {
                    native::document(
                        window,
                        self.id,
                        0,
                        self.conversation_document,
                        &document::conversation(&self.state, dark),
                    );
                    self.conversation_sent = Some(stamp);
                }
            }
            Section::Files => {
                let stamp = files_stamp(&self.state, self.sidebar.epoch(), dark);
                if self.files_sent.is_none_or(|sent| sent.stamp != stamp) {
                    let data_epochs = (self.state.file_data_epoch, self.state.patch_data_epoch);
                    let files = self.state.files.rows.len();
                    let patches = self.state.patches.len();
                    let incremental = self.files_sent.filter(|sent| {
                        sent.stamp.0 == stamp.0
                            && sent.data_epochs == data_epochs
                            && sent.files <= files
                            && sent.patches <= patches
                    });
                    let changes = document::FileChanges {
                        reset: incremental.is_none(),
                        file_offset: incremental.map_or(0, |sent| sent.files),
                        patch_offset: incremental.map_or(0, |sent| sent.patches),
                    };
                    native::document(
                        window,
                        self.id,
                        1,
                        self.state.file_document,
                        &document::files(
                            &self.state,
                            &self.sidebar.paths,
                            dark,
                            changes,
                            self.style,
                            self.wraps,
                        ),
                    );
                    self.files_sent = Some(FilesSent {
                        stamp,
                        data_epochs,
                        files,
                        patches,
                    });
                }
            }
            Section::Checks => {}
        }
    }
}

impl gpui::Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = platform::palette(window);
        if self.state.section == Section::Files {
            self.sidebar.refresh(
                &self.state.files.rows,
                self.state.file_data_epoch,
                platform::compare_names,
            );
        }
        if !self.shows_file_sidebar() {
            native::hide_file_footer(self.id);
        }
        self.send_documents(window);
        native::review_sheet(self.id, &super::review_flow::sheet(&self.state));
        let mut body = gh_design_system::column()
            .size_full()
            .gap_0()
            .text_color(p.foreground)
            .child(self.toolbar(p, window.viewport_size().width < px(1000.)))
            .child(self.status(p));
        match self.state.section {
            Section::Conversation => {
                let mut split = div().flex().flex_1().min_h_0().child(self.doc_panel(p));
                if self.show_sidebar {
                    split = split.child(self.conversation_sidebar(p));
                }
                body = body
                    .child(split)
                    .child(div().bg(p.content).child(self.conversation_controls(p)));
            }
            Section::Checks => {
                native::layout(window, self.id, -1, Default::default());
                body = body.child(self.checks_panel(p));
            }
            Section::Files => {
                let mut split = div().flex().flex_1().min_h_0();
                if self.show_sidebar {
                    split = split.child(self.file_tree(p));
                }
                body = body.child(split.child(self.doc_panel(p)));
            }
        }
        body.id("viewer-root")
            .track_focus(&self.focus)
            .on_action(cx.listener(|viewer, _: &Tab, window, cx| {
                viewer.backwards = false;
                window.focus_next(cx);
            }))
            .on_action(cx.listener(|viewer, _: &BackTab, window, cx| {
                viewer.backwards = true;
                window.focus_prev(cx);
            }))
    }
}

fn focus_conversation(id: u64, target: &str, cx: &mut App) {
    update(id, cx, |view| {
        view.state.comment_focus = Some(target.to_owned());
        view.state.comment_navigation += 1;
    });
}

#[cfg(all(test, feature = "render-fixture"))]
mod tests {
    use super::*;

    #[test]
    fn files_stamp_changes_when_a_delayed_summary_enables_line_comments() {
        let mut state = State::new(
            Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap(),
        );
        let summary = state
            .drain()
            .into_iter()
            .find(|read| read.resource == Resource::Summary)
            .unwrap();
        let initial = files_stamp(&state, 0, false);
        assert!(!document::can_comment(&state));
        let value = crate::viewer::fixture::response(&summary);
        state.complete(summary, Ok(value));
        assert!(document::can_comment(&state));
        assert_ne!(files_stamp(&state, 0, false), initial);
    }
}
