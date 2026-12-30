use super::*;
use crate::review::Target;
use gh_design_system::Sidebar as SidebarSurface;

impl Viewer {
    pub(super) fn conversation_sidebar(&self, p: Palette) -> impl IntoElement {
        let mut content = gh_design_system::column()
            .p_3()
            .gap_3()
            // A count of zero before the first page would be wrong.
            .when(self.state.activity.paging.loaded, |content| {
                content.child(self.activity_section(p))
            });
        if self.state.summary.is_some() {
            content = content
                .child(self.reviewers_section(p))
                .children(self.metadata_sections(p));
        }
        SidebarSurface::surface(p, 320.)
            .id("viewer-inspector")
            .border_l_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .track_scroll(&self.inspector_scroll)
            .child(
                content
                    .children(self.participants_inspector(p))
                    .children(self.lifecycle_inspector(p)),
            )
    }

    /// The row under the Conversation. A read-only viewer has none without something to load.
    pub(super) fn conversation_controls(&self, p: Palette) -> Option<Div> {
        let id = self.id;
        let url = self.state.link.canonical_url(Section::Conversation);
        let mut controls: Vec<Stateful<Div>> = Vec::new();
        // A viewer that cannot comment has one link to GitHub, in the toolbar.
        if self.host.writes.comment {
            controls.push(gh_design_system::control(
                "viewer-comment-browser",
                "New comment on GitHub",
                p,
                move |cx| open_browser(&url, cx),
            ));
        }
        // The row stays under the list, so a long Conversation needs no scrolling to it.
        if self.host.drawn && self.host.writes.discuss && self.state.summary.is_some() {
            controls.push(match self.state.comment_block() {
                None => {
                    // Another change holds the composer back until GitHub settles it.
                    let pending = self.state.writes.pending_target();
                    let enabled = matches!(pending, None | Some(Target::Comment));
                    let open = move |_: &mut Window, cx: &mut App| {
                        cx.defer(move |cx| update(id, cx, |view| view.state.open_comment()));
                    };
                    div()
                        .id("viewer-comment-entry")
                        .child(gh_design_system::button(
                            "viewer-add-comment",
                            "Add a comment…",
                            gh_design_system::ButtonStyle::Regular,
                            enabled,
                            p,
                            open,
                        ))
                }
                Some(reason) => div()
                    .id("viewer-comment-blocked")
                    .role(Role::Label)
                    .aria_label(reason)
                    .text_color(p.secondary)
                    .child(reason),
            });
        }
        if self.state.activity_filter.is_some() && !self.show_sidebar {
            controls.push(activity::clear_filter("viewer-controls-all", id, p));
        }
        // Before the first page there is nothing to add to. "Try again" repeats it.
        if self.state.activity.paging.next.is_some()
            || self.state.activity.paging.loaded
                && self.state.errors.contains_key(&Resource::Activity)
        {
            controls.push(gh_design_system::control(
                "viewer-more-activity",
                "Load activity",
                p,
                move |cx| update(id, cx, |view| view.state.next(Resource::Activity)),
            ));
        }
        if self.state.threads.paging.next.is_some()
            || self.state.threads.paging.loaded
                && self.state.errors.contains_key(&Resource::Threads)
        {
            controls.push(gh_design_system::control(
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
            controls.push(gh_design_system::control(
                "viewer-retry-replies",
                "Retry replies",
                p,
                move |cx| {
                    let thread = thread.clone();
                    update(id, cx, |view| view.state.next(Resource::Replies(thread)));
                },
            ));
        }
        (!controls.is_empty()).then(|| {
            gh_design_system::row()
                .px_4()
                .py_2()
                .flex_none()
                .flex_wrap()
                .border_t_1()
                .border_color(p.border)
                .bg(p.content)
                .children(controls)
        })
    }
}
