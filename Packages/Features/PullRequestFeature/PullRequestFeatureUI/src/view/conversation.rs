use super::*;

impl Viewer {
    pub(super) fn conversation_sidebar(&self, p: Palette) -> impl IntoElement {
        let id = self.id;
        let mut content = gh_design_system::column().p_4();
        if let Some(summary) = &self.state.summary {
            content = content
                .child(gh_design_system::label(
                    "Changes",
                    gh_design_system::typography::SECTION_TITLE,
                    p.secondary,
                ))
                .child(
                    gh_design_system::row()
                        .child(gh_design_system::label(
                            format!("+{}", summary.additions),
                            gh_design_system::typography::TOOLBAR_TITLE,
                            p.success,
                        ))
                        .child(gh_design_system::label(
                            format!("−{}", summary.deletions),
                            gh_design_system::typography::TOOLBAR_TITLE,
                            p.danger,
                        ))
                        .children(summary.changed_files.map(|count| {
                            gh_design_system::label(
                                format!("{count} files"),
                                gh_design_system::typography::TOOLBAR_TITLE,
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
                gh_design_system::typography::SECTION_TITLE,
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
                gh_design_system::typography::SECTION_TITLE,
                p.secondary,
            ));
            content = content.child(gh_design_system::label(
                match summary.mergeable.as_str() {
                    "CONFLICTING" => "Merge conflicts",
                    "MERGEABLE" => "No merge conflicts",
                    _ => "Checking merge status",
                },
                gh_design_system::typography::TOOLBAR_TITLE,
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
        gh_design_system::Sidebar::surface(p, 320.)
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
                gh_design_system::typography::METADATA,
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
                                gh_design_system::typography::TOOLBAR_TITLE,
                                p.foreground,
                            )
                            .truncate(),
                        )
                        .child(gh_design_system::label(
                            "Requested",
                            gh_design_system::typography::METADATA,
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
                gh_design_system::typography::METADATA,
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
                .child(gh_design_system::label(
                    status,
                    gh_design_system::typography::CAPTION,
                    color,
                )),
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
                gh_design_system::typography::METADATA,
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
                        gh_design_system::typography::CAPTION,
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
