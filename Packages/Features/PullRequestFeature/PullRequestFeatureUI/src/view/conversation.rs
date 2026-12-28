use super::*;
use gh_design_system::{
    ButtonStyle, Sidebar as SidebarSurface, button, form_group, icon, label, row_control,
    typography,
};

impl Viewer {
    pub(super) fn conversation_sidebar(&self, p: Palette, cx: &App) -> impl IntoElement {
        let mut content = gh_design_system::column().p_3().gap_3();
        if let Some(summary) = &self.state.summary {
            let changes = gh_design_system::row()
                .px_3()
                .py_2()
                .gap_2()
                .children(summary.changed_files.map(|count| {
                    label(format!("{count} files"), typography::BODY, p.foreground).flex_1()
                }))
                .child(label(
                    format!("+{}", summary.additions),
                    typography::METADATA,
                    p.success,
                ))
                .child(label(
                    format!("−{}", summary.deletions),
                    typography::METADATA,
                    p.danger,
                ));
            content = content.child(form_group("Changes", [changes], None, p));
        }
        SidebarSurface::surface(p, 320.)
            .id("viewer-inspector")
            .border_l_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .track_scroll(&self.inspector_scroll)
            .child(
                content
                    .child(self.reviews_inspector(p))
                    .child(self.threads_inspector(p))
                    .child(self.checks_inspector(p, cx))
                    .children(self.merge_inspector(p))
                    .children(self.participants_inspector(p))
                    .children(self.lifecycle_inspector(p)),
            )
    }

    fn checks_inspector(&self, p: Palette, cx: &App) -> Div {
        let id = self.id;
        let checks = &self.state.checks.rows;
        let shown = if self.inspector_all_checks {
            checks.rows.len()
        } else {
            4
        };
        let rows = checks
            .rows
            .iter()
            .take(shown)
            .enumerate()
            .map(|(index, check)| {
                crate::actions::row(&self.state, check, index, id, p, commands(cx).failure)
            });
        let mut controls = gh_design_system::row().flex_wrap().gap_1().p_2();
        if checks.rows.len() > 4 {
            let title = if self.inspector_all_checks {
                "Show less"
            } else {
                "Show more"
            };
            controls = controls.child(button(
                "viewer-inspector-check-disclosure",
                title,
                ButtonStyle::Small,
                true,
                p,
                move |_, cx| {
                    cx.defer(move |cx| {
                        update(id, cx, |view| {
                            view.inspector_all_checks = !view.inspector_all_checks;
                        })
                    })
                },
            ));
        }
        if checks.paging.next.is_some() {
            controls = controls.child(button(
                "viewer-inspector-next-checks",
                "Load more checks",
                ButtonStyle::Small,
                true,
                p,
                move |_, cx| {
                    cx.defer(move |cx| {
                        update(id, cx, |view| {
                            view.inspector_all_checks = true;
                            view.state.next(Resource::Checks);
                        })
                    })
                },
            ));
        }
        controls = controls.child(button(
            "viewer-show-checks",
            "View checks",
            ButtonStyle::Small,
            true,
            p,
            move |_, cx| {
                cx.defer(move |cx| {
                    update(id, cx, |view| view.state.select_section(Section::Checks))
                })
            },
        ));
        form_group(
            "Checks",
            self.checks_status(p)
                .into_iter()
                .chain(rows)
                .chain([controls]),
            None,
            p,
        )
    }

    fn merge_inspector(&self, p: Palette) -> Option<Div> {
        let summary = self.state.summary.as_ref()?;
        let (symbol, text, tint) = match (summary.state.as_str(), summary.mergeable.as_str()) {
            ("MERGED", _) => ("arrow.triangle.merge", "Merged", p.success),
            ("CLOSED", _) => ("xmark.circle", "Closed", p.secondary),
            (_, "CONFLICTING") => ("exclamationmark.triangle", "Merge conflicts", p.danger),
            (_, "MERGEABLE") => ("checkmark.circle", "No merge conflicts", p.success),
            _ => ("clock", "Checking merge status", p.secondary),
        };
        let conflicting = summary.state == "OPEN" && summary.mergeable == "CONFLICTING";
        let mut status = gh_design_system::column().px_3().py_2().gap_2().child(
            gh_design_system::row()
                .gap_2()
                .child(icon(symbol, tint))
                .child(
                    label(
                        text,
                        typography::BODY,
                        if conflicting { tint } else { p.foreground },
                    )
                    .when(conflicting, |text| {
                        text.font_weight(gpui::FontWeight::SEMIBOLD)
                    }),
                ),
        );
        if conflicting {
            let url = format!(
                "{}/conflicts",
                self.state.link.canonical_url(Section::Conversation)
            );
            status = status
                .child(label(
                    format!("Use GitHub's web editor or the command line to resolve conflicts with {} before continuing.", summary.base_ref_name),
                    typography::METADATA,
                    p.secondary,
                ))
                .child(gh_design_system::row().child(button(
                    "viewer-conflicts", "Resolve conflicts", ButtonStyle::Regular, true, p,
                    move |_, cx| open_browser(&url, cx),
                )));
        }
        Some(form_group("Merge status", [status], None, p))
    }

    fn reviews_inspector(&self, p: Palette) -> Div {
        let id = self.id;
        let mut group = gh_design_system::column()
            .gap_1()
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .p_2()
            .child(
                row_control("viewer-inspector-reviews", "Reviews", p, move |cx| {
                    update(id, cx, |view| {
                        view.reviews_expanded = !view.reviews_expanded
                    });
                })
                .aria_expanded(self.reviews_expanded)
                .gap_2()
                .child(icon(
                    if self.reviews_expanded {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    },
                    p.secondary,
                ))
                .child(label("Reviews", typography::SECTION_TITLE, p.foreground)),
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
        let reviews = crate::inspector::latest_reviews(&self.state.activity.rows, requests);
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
                row_control(
                    gpui::SharedString::from(format!("viewer-inspector-review:{target}")),
                    author.to_owned(),
                    p,
                    move |cx| focus_conversation(id, &target, cx),
                )
                .justify_between()
                .gap_1()
                .aria_label(format!("Go to {author}'s review. {status}"))
                .child(
                    label(author.to_owned(), typography::BODY, p.foreground)
                        .min_w_0()
                        .truncate(),
                )
                .child(label(status, typography::CAPTION, color).flex_none()),
            );
        }
        group
    }

    fn threads_inspector(&self, p: Palette) -> Div {
        let id = self.id;
        let mut group = gh_design_system::column()
            .gap_1()
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .p_2()
            .child(
                row_control("viewer-inspector-threads", "Threads", p, move |cx| {
                    update(id, cx, |view| {
                        view.threads_expanded = !view.threads_expanded
                    });
                })
                .aria_expanded(self.threads_expanded)
                .gap_2()
                .child(icon(
                    if self.threads_expanded {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    },
                    p.secondary,
                ))
                .child(label("Threads", typography::SECTION_TITLE, p.foreground)),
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
            let title = (self.host.thread_title)(title);
            let target = comment.id.clone();
            group = group.child(
                row_control(
                    gpui::SharedString::from(format!("viewer-inspector-thread:{}", thread.id)),
                    title.clone(),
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
                    label(title, typography::BODY, p.foreground)
                        .w_full()
                        .truncate(),
                )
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

    pub(super) fn conversation_controls(&self, p: Palette) -> Div {
        let id = self.id;
        let url = self.state.link.canonical_url(Section::Conversation);
        let mut controls = gh_design_system::row()
            .px_4()
            .py_2()
            .flex_none()
            .flex_wrap()
            .border_t_1()
            .border_color(p.border)
            .bg(p.content)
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
}
