use super::*;
use gh_design_system::{
    ButtonStyle, IconButtonKind, Segment, SegmentSelection, SegmentSize, StatusTone, Toolbar,
    WindowChrome, button, segmented_control, status_chip, toolbar_icon_button, typography,
    unavailable_toolbar_toggle,
};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use gpui::{Bounds, Pixels, Rgba};
use std::{cell::Cell, rc::Rc};

impl Viewer {
    pub(super) fn toolbar(&self, p: Palette, compact: bool) -> impl IntoElement {
        let id = self.id;
        let glass = !p.solid && (self.host.supports_toolbar_glass)(id);
        let layout = self.host.layout_toolbar_glass;
        let has_sidebar = !matches!(self.state.section, Section::Comments | Section::Merge);
        if !glass {
            layout(id, true, None, 0);
            layout(id, false, None, 0);
        }
        let outline = self.toolbar_outline(glass, true, 0);
        let toggle = if has_sidebar {
            toolbar_icon_button(
                "viewer-sidebar",
                if self.show_sidebar {
                    "Hide sidebar"
                } else {
                    "Show sidebar"
                },
                "sidebar.left",
                IconButtonKind::Toggle(self.show_sidebar),
                outline,
                p,
                move |_, cx| {
                    cx.defer(move |cx| {
                        update(id, cx, |view| {
                            view.show_sidebar = !view.show_sidebar;
                            view.reveal_file |= view.shows_file_sidebar();
                        })
                    });
                },
            )
            .into_any_element()
        } else {
            // It keeps its place, so the title does not move between the sections.
            unavailable_toolbar_toggle(
                "viewer-sidebar",
                "Sidebar",
                "This section has no sidebar",
                "sidebar.left",
                outline,
                p,
            )
            .into_any_element()
        };
        // The native glass draws the symbol: 0 hidden, 1 shown, 2 unavailable.
        let variant = if has_sidebar {
            u8::from(self.show_sidebar)
        } else {
            2
        };
        let leading = toolbar_controls(div().relative())
            .child(toggle)
            .when(glass, |group| {
                group.child(glass_frame(move |bounds, _, _| {
                    layout(id, true, Some(bounds), variant);
                }))
            });
        let toolbar = Toolbar::row(p, !self.host.drawn)
            .when(compact, |row| row.gap_1())
            .child(leading);
        let summary = self.state.summary.as_ref();
        let address = &self.state.link.address;
        let mut title = gh_design_system::column().gap_0().flex_1().min_w_0();
        if let Some(summary) = summary.filter(|summary| !compact && !summary.title.is_empty()) {
            title = title.child(WindowChrome::title(summary.title.clone(), p));
        }
        let mut metadata = gh_design_system::row().gap_1().min_w_0();
        if let Some(summary) = summary {
            let (label, tone) = if summary.is_draft {
                ("Draft", StatusTone::Neutral)
            } else {
                match summary.state.as_str() {
                    "OPEN" => ("Open", StatusTone::Success),
                    "MERGED" => ("Merged", StatusTone::Neutral),
                    "CLOSED" => ("Closed", StatusTone::Danger),
                    _ => ("Pull request", StatusTone::Neutral),
                }
            };
            metadata = metadata.child(status_chip("viewer-pr-state", label, tone, p));
        }
        let (repository, number) = (address.repository.full_name(), address.number);
        let url = self.state.link.github_url(self.state.section);
        let name = format!("Open {repository} #{number} on GitHub");
        let text = |text: String| gh_design_system::label(text, typography::METADATA, p.secondary);
        // As high as the state beside it, so the title keeps its place.
        let link = gh_design_system::row_control("viewer-github", name.clone(), p, move |cx| {
            open_browser(&url, cx);
        })
        .role(Role::Link)
        .min_h(px(18.))
        .h(px(18.))
        .px_1()
        .gap_1()
        .min_w_0()
        .child(text(repository).min_w_0().truncate())
        .child(text(format!("#{number}")).flex_none());
        title = title.child(metadata.child(
            toolbar_controls(div().min_w_0()).child(gh_design_system::tooltip(
                link,
                name.into(),
                p,
            )),
        ));
        let sections = [
            Section::Conversation,
            Section::Comments,
            Section::Checks,
            Section::Files,
        ];
        let state = &self.state;
        let counts = [
            (&state.activity.paging, state.activity.rows.len()),
            (&state.threads.paging, state.threads.rows.len()),
            (&state.checks.rows.paging, state.checks.rows.rows.len()),
            (&state.files.paging, state.files.rows.len()),
        ];
        // Review… is only in Files changed, so its tab shows that a review waits there.
        let unsent = (!self.state.writes.formal.is_empty()).then(|| "Unsent review".into());
        let segments = ["Conversation", "Comments", "Checks", "Files changed"]
            .into_iter()
            .zip(counts)
            .map(|(title, (paging, count))| Segment {
                title: title.into(),
                count: paging.loaded.then_some(count as u64),
                more: paging.next.is_some(),
                note: unsent.clone().filter(|_| title == "Files changed"),
            })
            .collect::<Vec<_>>();
        let selection = sections
            .iter()
            .position(|section| *section == self.state.section)
            .unwrap_or(sections.len());
        let tabs = segmented_control(
            "viewer-sections",
            "Pull request sections",
            &segments,
            SegmentSelection {
                index: selection,
                enabled: true,
            },
            if compact {
                SegmentSize::Regular
            } else {
                SegmentSize::Large
            },
            p,
            move |index, cx| {
                cx.defer(move |cx| {
                    update(id, cx, |view| {
                        view.state.select_section(sections[index]);
                    })
                })
            },
        );
        let files = self.state.section == Section::Files;
        if !files {
            layout(id, false, None, 0);
        }
        // The slot stays, so the progress does not move the other items.
        let progress = div()
            .flex_none()
            .size(px(16.))
            .children(self.state.refreshing().then(|| {
                gh_design_system::spinner("viewer-refreshing", "Refreshing the pull request", p)
            }));
        let mut actions = toolbar_controls(gh_design_system::row().gap_1())
            .child(progress)
            .when(!files, |actions| {
                actions.child(self.merge_button(p, compact))
            });
        if !self.host.writes.comment {
            let url = self.state.link.github_url(self.state.section);
            actions = actions.child(button(
                "viewer-open-github",
                "Open in GitHub",
                ButtonStyle::Regular,
                true,
                p,
                move |_, cx| open_browser(&url, cx),
            ));
        }
        if files {
            actions = actions.child(
                gh_design_system::row()
                    .relative()
                    .child(self.diff_settings(p, glass))
                    .when(glass, |icons| {
                        icons.child(glass_frame(move |bounds, _, _| {
                            layout(id, false, Some(bounds), 0);
                        }))
                    }),
            );
        }
        if files
            && self.host.writes.review
            && (self.state.writes.formal.revision.is_some()
                || (self.state.review_revision().is_some()
                    && self.state.review_allowed(crate::review::Event::Comment)))
            && self.state.writes.phase().is_none()
        {
            actions = actions.child(button(
                "viewer-review",
                "Review…",
                ButtonStyle::Primary,
                true,
                p,
                move |_, cx| cx.defer(move |cx| (commands(cx).open_review)(id, cx)),
            ));
        }
        toolbar
            .child(title)
            .child(toolbar_controls(div().flex_none()).child(tabs))
            .child(div().flex().flex_1().justify_end().child(actions))
    }

    fn toolbar_outline(&self, glass: bool, leading: bool, index: u8) -> Option<Box<dyn Fn(Rgba)>> {
        if !glass {
            return None;
        }
        let id = self.id;
        let draw = self.host.draw_toolbar_outline;
        Some(Box::new(move |color| {
            draw(id, leading, index, color.into())
        }))
    }

    fn diff_settings(&self, p: Palette, glass: bool) -> Div {
        let id = self.id;
        let mut model = Menu {
            title: "Diff settings".into(),
            entries: [
                ("unified", "Unified diff", self.style == "unified"),
                ("split", "Split diff", self.style == "split"),
            ]
            .into_iter()
            .map(|(id, title, checked)| {
                MenuEntry::Item(MenuItem {
                    id: id.into(),
                    title: title.into(),
                    checked,
                    enabled: true,
                    shortcut: None,
                })
            })
            .collect(),
        };
        model.entries.extend([
            MenuEntry::Separator,
            MenuEntry::Item(MenuItem {
                id: "viewed".into(),
                title: "Manage viewed on GitHub".into(),
                checked: false,
                enabled: self.state.selected.is_some(),
                shortcut: None,
            }),
        ]);
        let viewed_url = self.state.selected.as_ref().map(|selection| {
            (self.host.digest)(&selection.path).map_or_else(
                || self.state.link.canonical_url(Section::Files),
                |digest| self.state.link.github_file_url(&digest),
            )
        });
        let anchor = Rc::new(Cell::new(None));
        let layout = anchor.clone();
        div()
            .relative()
            .child(toolbar_icon_button(
                "viewer-diff-settings",
                "Diff settings",
                "gearshape",
                IconButtonKind::Menu,
                self.toolbar_outline(glass, false, 0),
                p,
                move |window, cx| {
                    if let Some(anchor) = anchor.get() {
                        let viewed_url = viewed_url.clone();
                        (commands(cx).show_menu)(
                            &model,
                            anchor,
                            window,
                            Box::new(move |choice, cx| {
                                let Some(choice) = choice else { return };
                                let mut browser = None;
                                update(id, cx, |view| {
                                    if view.state.section != Section::Files {
                                        return;
                                    }
                                    match choice.as_str() {
                                        "unified" if view.style != "unified" => {
                                            view.style = "unified"
                                        }
                                        "split" if view.style != "split" => view.style = "split",
                                        "viewed" => {
                                            browser = viewed_url;
                                            return;
                                        }
                                        _ => return,
                                    }
                                    view.state.files_version += 1;
                                });
                                if let Some(url) = browser {
                                    open_browser(&url, cx);
                                }
                            }),
                            cx,
                        );
                    }
                },
            ))
            .child(
                canvas(
                    move |bounds, _, _| layout.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }

    pub(super) fn doc_panel(&self, p: Palette) -> Div {
        let layout = self.host.layout;
        let id = self.id;
        let section = self.section_number();
        div().flex_1().min_w_0().min_h_0().bg(p.content).child(
            div()
                .id("viewer-document")
                .track_focus(&self.document_focus)
                .tab_stop(true)
                .role(Role::Group)
                .aria_label("Pull request summary and activity")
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
            Section::Conversation => &[
                Resource::Summary,
                Resource::Checks,
                Resource::Activity,
                Resource::Threads,
            ][..],
            Section::Comments => &[Resource::Summary, Resource::Threads][..],
            Section::Checks | Section::Merge => &[Resource::Summary][..],
            Section::Files => &[Resource::Files, Resource::FileThreads, Resource::Patch][..],
        };
        let mut statuses = Vec::new();
        if self.state.section == Section::Files
            && let Some(error) = self.state.file_viewed_error()
        {
            let message = gh_design_system::alert_line(
                "viewer-status-viewed",
                format!(
                    "Couldn’t update Viewed for {}. {}",
                    error.file, error.message
                ),
                typography::METADATA,
                p.danger,
            )
            .max_w_full();
            statuses.push(message);
        }
        // Reads that fail for one cause give one line.
        let mut shown = Vec::new();
        for resource in resources {
            if let Some(error) = self.state.errors.get(resource) {
                if *resource != Resource::Patch && shown.contains(&error) {
                    continue;
                }
                shown.push(error);
                // Named for the read, so a line keeps its node when another one goes.
                let message = gh_design_system::alert_line(
                    gpui::SharedString::from(format!("viewer-status-{resource:?}")),
                    error.clone(),
                    typography::METADATA,
                    p.danger,
                );
                if *resource == Resource::Patch {
                    let id = self.id;
                    statuses.push(gh_design_system::row().gap_2().child(message).child(
                        gh_design_system::control(
                            "viewer-retry-patch",
                            "Retry diff",
                            p,
                            move |cx| update(id, cx, |view| view.state.retry_patch()),
                        ),
                    ));
                } else {
                    statuses.push(message);
                }
            // The toolbar shows a refresh, so this row must not push the content down.
            } else if self.state.loading(resource) && !self.state.refreshing() {
                let text = super::status_header::loading_text(resource);
                statuses.push(gh_design_system::progress_line(
                    gpui::SharedString::from(format!("viewer-status-{resource:?}")),
                    text,
                    self.state.has_data(resource),
                    typography::METADATA,
                    p.secondary,
                ));
            }
        }
        statuses.extend(self.try_again(resources, p));
        if let Some(error) = &self.state.renderer_error {
            statuses.push(gh_design_system::alert_line(
                "viewer-status-renderer",
                error.clone(),
                typography::METADATA,
                p.danger,
            ));
        }
        statuses.extend(self.state.ended.then(|| super::close::ended_status(p)));
        if !self.state.ended && self.state.writes.composer.is_none() {
            if let Some(message) = &self.state.writes.message {
                let line = if self.state.writes.failed {
                    gh_design_system::alert_line(
                        "viewer-status-write",
                        message.clone(),
                        typography::METADATA,
                        p.danger,
                    )
                } else {
                    gh_design_system::status_line(
                        "viewer-status-write",
                        message.clone(),
                        typography::METADATA,
                        p.secondary,
                    )
                };
                let mut status = gh_design_system::row().gap_2().child(line);
                if self.state.writes.phase() == Some(crate::review::Phase::Uncertain) {
                    let id = self.id;
                    status = status.child(gh_design_system::control(
                        "viewer-review-confirm",
                        "Check on GitHub…",
                        p,
                        move |cx| {
                            let resume = commands(cx).resume_review.clone();
                            resume(id, cx);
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
                statuses.push(gh_design_system::status_line(
                    "viewer-status-write",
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
}

fn toolbar_controls(container: Div) -> Div {
    container
        .occlude()
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
}

fn glass_frame(
    layout: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    canvas(layout, |_, (), _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}
