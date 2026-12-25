use super::*;
use gh_design_system::{Toolbar, WindowChrome};

impl Viewer {
    pub(super) fn toolbar(&self, p: Palette, compact: bool) -> impl IntoElement {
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
                    && self.state.review_allowed(crate::review::Event::Comment)))
            && self.state.writes.phase().is_none()
        {
            actions = actions.child(toolbar_control(gh_design_system::control(
                "viewer-review",
                "Review…",
                p,
                move |cx| {
                    (commands(cx).open_review)(id, cx);
                },
            )));
        }
        toolbar.child(sections).child(actions)
    }

    pub(super) fn doc_panel(&self, p: Palette) -> Div {
        let layout = self.host.layout;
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
                            layout(window, id, section, bounds);
                        },
                    )
                    .size_full(),
                ),
        )
    }

    pub(super) fn status(&self, p: Palette) -> Div {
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
                    gh_design_system::typography::METADATA,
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
                    gh_design_system::typography::METADATA,
                    p.secondary,
                ));
            }
        }
        if let Some(error) = &self.state.renderer_error {
            statuses.push(gh_design_system::label(
                error.clone(),
                gh_design_system::typography::METADATA,
                p.danger,
            ));
        }
        if self.state.writes.composer.is_none() {
            if let Some(message) = &self.state.writes.message {
                let mut status = gh_design_system::row()
                    .gap_2()
                    .child(gh_design_system::label(
                        message.clone(),
                        gh_design_system::typography::METADATA,
                        p.secondary,
                    ));
                if self.state.writes.phase() == Some(crate::review::Phase::Uncertain) {
                    let id = self.id;
                    status = status.child(gh_design_system::control(
                        "viewer-review-confirm",
                        "Check on GitHub…",
                        p,
                        move |cx| {
                            (commands(cx).resume_review)(id, cx);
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
            } else if self.state.writes.phase() == Some(crate::review::Phase::Sending) {
                statuses.push(gh_design_system::label(
                    "Sending to GitHub…",
                    gh_design_system::typography::METADATA,
                    p.secondary,
                ));
            }
        }
        if statuses.is_empty() {
            div()
        } else {
            gh_design_system::row()
                .flex_wrap()
                .px_4()
                .py_1()
                .children(statuses)
        }
    }
}
