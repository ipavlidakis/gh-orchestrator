//! The Comments section: every loaded review thread, with filters.
use super::menus::{MenuButton, item};
use super::*;
use crate::commands::resolve_thread;
use crate::review::Target;
use crate::state::{CommentFilter, ThreadRow};
use gh_design_system::{
    ButtonStyle, Segment, SegmentSelection, SegmentSize, StatusTone, button_with_accessible_name,
    column, icon, inset_row_control, label, radius, row, segmented_control, spinner, status_chip,
    typography,
};
use gh_presentation::menu::MenuEntry;
use gpui::{FontWeight, SharedString};
use pull_request_feature_core::html;

const AVATAR: f32 = 28.;

impl Viewer {
    /// Asks the native host for the avatars of people who started a thread.
    pub(super) fn request_comment_avatars(&mut self) {
        let options = Default::default();
        let missing: Vec<_> = self
            .state
            .listed_threads(&crate::state::CommentOptions {
                filter: CommentFilter::All,
                ..options
            })
            .into_iter()
            .filter_map(|row| row.first?.author.as_ref()?.avatar_url.clone())
            .filter(|address| !self.avatars.borrow().contains_key(address))
            .collect();
        for address in missing {
            self.avatars.borrow_mut().insert(address.clone(), None);
            (self.host.load_avatar)(self.id, &address);
        }
        self.request_drawn_avatars();
    }

    pub(super) fn comments_panel(&self, p: Palette) -> impl IntoElement {
        let id = self.id;
        let threads = &self.state.threads;
        let rows = self.state.listed_threads(&self.comment_options);
        let mut content = column()
            .px_5()
            .py_6()
            .gap_3()
            .max_w(px(800.))
            .w_full()
            .child(label("Comments", typography::DISPLAY_TITLE, p.foreground))
            .child(self.comment_controls(p));
        if !rows.is_empty() {
            let last = rows.len() - 1;
            content = content.child(
                column()
                    .gap_0()
                    .rounded(px(radius::SETTINGS_CARD))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .children(rows.iter().enumerate().map(|(index, thread)| {
                        self.thread_row(thread, p)
                            .when(index < last, |row| row.border_b_1().border_color(p.border))
                    })),
            );
        } else if threads.paging.loaded {
            let (title, detail) = self.state.no_threads_text();
            content = content.child(
                column()
                    .items_center()
                    .py(px(72.))
                    .child(icon("bubble.left.and.bubble.right", p.secondary).points(28))
                    .child(
                        label(title, typography::PAGE_TITLE, p.foreground)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(label(detail, typography::TOOLBAR_TITLE, p.secondary)),
            );
        }
        if threads.paging.next.is_some() || self.state.errors.contains_key(&Resource::Threads) {
            content = content.child(row().child(gh_design_system::control(
                "viewer-comments-more",
                "Load more comments",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::Threads)),
            )));
        }
        div()
            .id("viewer-comments-panel")
            .bg(p.content)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.comments_scroll)
            .child(div().flex().justify_center().child(content))
    }

    fn comment_controls(&self, p: Palette) -> Div {
        let id = self.id;
        let options = &self.comment_options;
        let segments = CommentFilter::ALL.map(|filter| {
            let mut counted = options.clone();
            counted.filter = filter;
            Segment {
                title: filter.title().into(),
                count: self
                    .state
                    .threads
                    .paging
                    .loaded
                    .then(|| self.state.listed_threads(&counted).len() as u64),
                more: self.state.threads.paging.next.is_some(),
                note: None,
            }
        });
        let filters = segmented_control(
            "viewer-comment-filter",
            "Comment filter",
            &segments,
            SegmentSelection {
                index: options.filter as usize,
                enabled: true,
            },
            SegmentSize::Large,
            p,
            move |index, cx| {
                cx.defer(move |cx| {
                    update(id, cx, |view| {
                        view.comment_options.filter = CommentFilter::ALL[index];
                    })
                })
            },
        );
        let mut entries = vec![
            item("outdated", "Hide outdated", options.hide_outdated),
            MenuEntry::Separator,
            item("author:", "All authors", options.author.is_none()),
        ];
        entries.extend(self.state.comment_authors().into_iter().map(|author| {
            item(
                format!("author:{author}"),
                author,
                options.author.as_deref() == Some(author),
            )
        }));
        let narrowed = options.hide_outdated || options.author.is_some();
        let filter = MenuButton {
            id: "viewer-comment-options",
            title: if narrowed {
                "Filter comments (on)"
            } else {
                "Filter comments"
            },
            symbol: if narrowed {
                "line.3.horizontal.decrease.circle.fill"
            } else {
                "line.3.horizontal.decrease"
            },
            enabled: true,
            entries,
        };
        let order = MenuButton {
            id: "viewer-comment-order",
            title: "Sort comments",
            symbol: "list.bullet",
            enabled: true,
            entries: vec![
                item("file", "File and line", !options.newest_first),
                item("newest", "Newest first", options.newest_first),
            ],
        };
        row()
            .child(filters)
            .child(div().flex_1())
            .child(self.menu_button(filter, p, |view, choice| {
                let options = &mut view.comment_options;
                if choice == "outdated" {
                    options.hide_outdated = !options.hide_outdated;
                } else if let Some(author) = choice.strip_prefix("author:") {
                    options.author = (!author.is_empty()).then(|| author.to_owned());
                }
            }))
            .child(self.menu_button(order, p, |view, choice| {
                view.comment_options.newest_first = choice == "newest";
            }))
    }

    fn thread_row(&self, row: &ThreadRow, p: Palette) -> Div {
        let id = self.id;
        let thread = row.thread;
        let (directory, name) = thread
            .path
            .rsplit_once('/')
            .unwrap_or(("", thread.path.as_str()));
        let place = match row.line() {
            Some(line) => format!("{name}:{line}"),
            None => name.to_owned(),
        };
        let full = match row.line() {
            Some(line) => format!("{}:{line}", thread.path),
            None => thread.path.clone(),
        };
        let excerpt = row.first.map_or_else(
            || "The comments in this thread are not available.".to_owned(),
            |comment| {
                // GitHub's HTML has the text without the Markdown marks.
                // ponytail: parsed at each render; keep it in the state if a long list is slow.
                let html = comment.body_html.as_deref().and_then(html::first_line);
                html.unwrap_or_else(|| {
                    let line = comment.body.lines().find(|line| !line.trim().is_empty());
                    line.map_or_else(String::new, |line| (self.host.thread_title)(line))
                })
            },
        );
        let (status, tone) = if thread.is_resolved {
            ("Resolved", StatusTone::Success)
        } else {
            ("Unresolved", StatusTone::Warning)
        };
        let replies = match (row.replies, row.more_replies) {
            (0, false) => None,
            (0, true) => Some("More replies".to_owned()),
            (1, false) => Some("1 reply".to_owned()),
            (count, false) => Some(format!("{count} replies")),
            (count, true) => Some(format!("{count}+ replies")),
        };
        let author = row.first.and_then(|comment| comment.author.as_ref());
        let started = row.first.map(|comment| {
            let name = author.map_or("Deleted user", |author| author.login.as_str());
            let time = (self.host.relative_time)(comment.created_at);
            format!("{name} · {time}")
        });
        let byline = started
            .into_iter()
            .chain(replies)
            .collect::<Vec<_>>()
            .join(" · ");
        let outdated = if thread.is_outdated { ", outdated" } else { "" };
        let destination = if self.host.drawn {
            "GitHub"
        } else if self.state.is_file_gone(&thread.path) {
            "Conversation. The file is no longer in the diff"
        } else {
            "Files changed"
        };
        let name =
            format!("Open {place} in {destination}. {status}{outdated}. {byline}. {excerpt}");
        let key = |part: &str| SharedString::from(format!("viewer-comment-{part}:{}", thread.id));
        let target = thread.id.clone();
        // Files changed cannot show a thread here, so GitHub does, as the name says.
        let browser = self.host.drawn.then(|| {
            row.first.map_or_else(
                || self.state.link.canonical_url(Section::Conversation),
                |comment| comment.url.clone(),
            )
        });
        let heading = gh_design_system::row()
            .min_w_0()
            .child(gh_design_system::tooltip(
                label(place.clone(), typography::BODY, p.foreground)
                    .id(key("place"))
                    .min_w_0()
                    .truncate()
                    .font_family(gh_design_system::family::path())
                    .font_weight(FontWeight::MEDIUM),
                full.into(),
                p,
            ))
            .child(status_chip(key("status"), status, tone, p))
            .when(thread.is_outdated, |row| {
                row.child(status_chip(
                    key("outdated"),
                    "Outdated",
                    StatusTone::Neutral,
                    p,
                ))
            })
            .child(
                label(directory.to_owned(), typography::CAPTION, p.secondary)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            );
        let open =
            inset_row_control(
                key("open"),
                name,
                "viewer-comment-row",
                p,
                move |cx| match &browser {
                    Some(url) => open_browser(url, cx),
                    None => update(id, cx, |view| view.open_thread(&target)),
                },
            )
            .role(Role::Link)
            .flex_1()
            .min_w_0()
            .justify_start()
            .items_start()
            .gap_3()
            .px_3()
            .py_2()
            .child(self.avatar(
                author.map_or("", |author| author.login.as_str()),
                author.and_then(|author| author.avatar_url.as_ref()),
                AVATAR,
                p,
            ))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(heading)
                    .child(
                        label(excerpt, typography::TOOLBAR_TITLE, p.foreground)
                            .font_weight(FontWeight::NORMAL)
                            .truncate(),
                    )
                    .child(
                        label(byline, typography::METADATA, p.secondary)
                            .font_weight(FontWeight::NORMAL)
                            .truncate(),
                    ),
            );
        let line = div()
            .flex()
            .items_center()
            .child(open)
            .child(self.thread_actions(row, &place, p));
        if !self.host.drawn {
            return line;
        }
        column()
            .gap_0()
            .child(line)
            .child(self.thread_comments(thread, p))
    }

    fn thread_actions(&self, row: &ThreadRow, place: &str, p: Palette) -> Div {
        let id = self.id;
        let thread = row.thread;
        let writes = &self.state.writes;
        let idle = writes.phase().is_none();
        let target = Target::Resolution(thread.id.clone());
        let resolving = writes.pending_target() == Some(target);
        let change = |allowed: Option<bool>| allowed == Some(true);
        let (title, allowed) = if thread.is_resolved {
            ("Unresolve", change(thread.viewer_can_unresolve))
        } else {
            ("Resolve", change(thread.viewer_can_resolve))
        };
        let key = |part: &str| SharedString::from(format!("viewer-comment-{part}:{}", thread.id));
        let reply = thread.id.clone();
        let resolve = thread.id.clone();
        gh_design_system::row()
            .flex_none()
            .pr_3()
            .when(resolving, |row| {
                row.child(spinner(key("progress"), "Updating the thread", p))
            })
            .when(
                self.host.writes.discuss && change(thread.viewer_can_reply),
                |row| {
                    row.child(button_with_accessible_name(
                        key("reply"),
                        "Reply",
                        format!("Reply to {place}"),
                        ButtonStyle::Regular,
                        idle,
                        p,
                        move |_, cx| {
                            let reply = Target::Reply(reply.clone());
                            cx.defer(move |cx| {
                                update(id, cx, |view| view.state.writes.open(reply))
                            });
                        },
                    ))
                },
            )
            .when(self.host.writes.resolve && allowed, |row| {
                row.child(button_with_accessible_name(
                    key("resolve"),
                    title,
                    format!("{title} {place}"),
                    ButtonStyle::Regular,
                    idle,
                    p,
                    move |_, cx| {
                        let thread = resolve.clone();
                        cx.defer(move |cx| resolve_thread(id, &thread, cx));
                    },
                ))
            })
    }

    /// Follows the same permalink as a thread in Conversation.
    fn open_thread(&mut self, thread: &str) {
        if let Some(link) = self
            .state
            .thread_url(thread, self.host.digest)
            .and_then(|url| Link::parse(&url))
        {
            self.state.present(link);
        }
    }
}
