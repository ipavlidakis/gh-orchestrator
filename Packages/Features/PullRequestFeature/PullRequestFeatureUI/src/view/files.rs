use super::*;
use gh_design_system::{
    Sidebar as SidebarSurface, icon, label, row_control, sidebar_row, typography,
};
use gpui::{MouseDownEvent, MouseMoveEvent, Pixels};

pub(super) const DEFAULT_SIDEBAR_WIDTH: f32 = 260.;
const MIN_SIDEBAR_WIDTH: f32 = 180.;
const MAX_SIDEBAR_WIDTH: f32 = 480.;
const DIVIDER_WIDTH: f32 = 6.;
const MIN_DIFF_WIDTH: f32 = 520.;

pub(super) fn sidebar_width(window: &Window, requested: f32) -> f32 {
    constrained_width(window.viewport_size().width, requested)
}

fn constrained_width(viewport: Pixels, requested: f32) -> f32 {
    let available = f32::from(viewport) - MIN_DIFF_WIDTH - DIVIDER_WIDTH;
    requested.clamp(
        MIN_SIDEBAR_WIDTH,
        available.clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH),
    )
}

impl Viewer {
    pub(super) fn file_divider(
        &self,
        p: Palette,
        width: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(DIVIDER_WIDTH))
            .flex()
            .flex_none()
            .justify_center()
            .bg(p.sidebar)
            .cursor_col_resize()
            .child(div().w(px(1.)).h_full().bg(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                    view.file_sidebar_drag_offset = Some(f32::from(event.position.x) - width);
                    cx.stop_propagation();
                }),
            )
    }

    pub(super) fn drag_file_divider(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(offset) = self.file_sidebar_drag_offset else {
            return;
        };
        if !event.dragging() {
            self.file_sidebar_drag_offset = None;
            return;
        }
        let width = sidebar_width(window, f32::from(event.position.x) - offset);
        if width != sidebar_width(window, self.file_sidebar_width) {
            self.file_sidebar_width = width;
            cx.notify();
        }
    }

    pub(super) fn file_tree(&mut self, p: Palette, width: f32) -> impl IntoElement {
        let layout = self.host.layout_file_footer;
        let id = self.id;
        let heading = gh_design_system::row()
            .px_4()
            .py_1()
            .min_h(px(34.))
            .flex_none()
            .flex_wrap()
            .justify_between()
            .gap_x_2()
            .child(label(
                format!(
                    "{} of {} files · {} viewed",
                    self.sidebar.paths.len(),
                    self.state.changed_files,
                    self.sidebar.viewed
                ),
                typography::METADATA,
                p.secondary,
            ))
            .children(self.state.summary.as_ref().map(|summary| {
                gh_design_system::row()
                    .flex_none()
                    .gap_1()
                    .child(label(
                        format!("+{}", summary.additions),
                        typography::METADATA,
                        p.success,
                    ))
                    .child(label(
                        format!("−{}", summary.deletions),
                        typography::METADATA,
                        p.danger,
                    ))
            }));
        let reveal_file = std::mem::take(&mut self.reveal_file);
        let visible = self
            .sidebar
            .visible_file
            .as_deref()
            .or_else(|| self.state.selected.as_ref().map(|file| file.path.as_str()));
        let mut rows = Vec::new();
        self.tree_rows(&mut rows, &self.sidebar.tree, 0, p, visible);
        if reveal_file
            && let Some(index) = rows
                .iter()
                .position(|(path, _)| path.is_some() && *path == visible)
        {
            self.sidebar_scroll.scroll_to_item(index);
        }
        let mut sidebar = gh_design_system::column()
            .px_2()
            .gap_0()
            .children(rows.into_iter().map(|(_, row)| row));
        if self.sidebar.paths.is_empty() && !self.state.files.rows.is_empty() {
            sidebar = sidebar.child(label(
                "No matching files",
                typography::METADATA,
                p.secondary,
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
        SidebarSurface::surface(p, width)
            .child(heading)
            .child(
                sidebar
                    .id(("viewer-file-tree", self.sidebar.epoch()))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.sidebar_scroll),
            )
            .children((!self.host.drawn).then(|| {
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
                                layout(id, bounds, &controls);
                            },
                        )
                        .size_full(),
                    )
            }))
    }

    fn tree_rows<'a>(
        &'a self,
        rows: &mut Vec<(Option<&'a str>, Stateful<Div>)>,
        nodes: &'a [Node],
        depth: usize,
        p: Palette,
        visible: Option<&str>,
    ) {
        let id = self.id;
        let inset = px(8. + (depth.min(8) as f32 * 14.));
        for node in nodes {
            let file = match node {
                Node::Folder {
                    chain,
                    name,
                    children,
                } => {
                    let expanded = self.sidebar.expanded(chain);
                    let key = gpui::SharedString::from(format!("viewer-folder:{}", chain[0]));
                    let target = chain.clone();
                    let control = row_control(key, name.clone(), p, move |cx| {
                        update(id, cx, |view| view.sidebar.toggle(&target));
                    });
                    rows.push((
                        None,
                        sidebar_row(control, false, p)
                            .aria_expanded(expanded)
                            .pl(inset)
                            .gap_1()
                            .child(icon(
                                if expanded {
                                    "chevron.down"
                                } else {
                                    "chevron.right"
                                },
                                p.secondary,
                            ))
                            .child(
                                label(name.clone(), typography::BODY, p.foreground)
                                    .min_w_0()
                                    .truncate(),
                            ),
                    ));
                    if expanded {
                        self.tree_rows(rows, children, depth + 1, p, visible);
                    }
                    continue;
                }
                Node::File(index) => &self.state.files.rows[*index],
            };
            let path = file.path.clone();
            let viewed = file.viewer_viewed_state == "VIEWED";
            let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
            let selected = visible == Some(path.as_str());
            let key = gpui::SharedString::from(format!("viewer-file:{path}"));
            let control = row_control(key, path.clone(), p, move |cx| {
                update(id, cx, |view| {
                    view.follow_visible_file(&path);
                    view.state.focus_file(path.clone());
                });
            });
            let trailing = if viewed {
                div().flex_none().child(icon("eye.fill", p.foreground))
            } else {
                gh_design_system::row()
                    .flex_none()
                    .gap_1()
                    .child(label(
                        format!("+{}", file.additions),
                        typography::CAPTION,
                        p.success,
                    ))
                    .child(label(
                        format!("−{}", file.deletions),
                        typography::CAPTION,
                        p.danger,
                    ))
            };
            rows.push((
                Some(&file.path),
                sidebar_row(control, selected, p)
                    .aria_selected(selected)
                    .aria_value(if viewed {
                        "Viewed".to_owned()
                    } else {
                        format!("{} additions, {} deletions", file.additions, file.deletions)
                    })
                    .pl(inset)
                    .gap_1()
                    .child(icon("doc", p.secondary))
                    .child(
                        label(name, typography::BODY, p.foreground)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(trailing),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_width_keeps_the_diff_readable_at_both_window_sizes() {
        assert_eq!(constrained_width(px(1180.), 400.), 400.);
        assert_eq!(constrained_width(px(1180.), 700.), MAX_SIDEBAR_WIDTH);
        assert_eq!(constrained_width(px(860.), 400.), 334.);
        assert_eq!(constrained_width(px(860.), 100.), MIN_SIDEBAR_WIDTH);
    }
}
