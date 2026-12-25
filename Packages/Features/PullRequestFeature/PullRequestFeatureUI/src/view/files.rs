use super::*;

impl Viewer {
    pub(super) fn file_tree(&mut self, p: Palette) -> impl IntoElement {
        let layout = self.host.layout_file_footer;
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
                13.,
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
                12.,
                p.secondary,
            ));
        }
        if let Some(selection) = &self.state.selected {
            let url = (self.host.digest)(&selection.path).map_or_else(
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
        div()
            .flex()
            .flex_col()
            .w(px(260.))
            .flex_none()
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
                                layout(id, bounds, &controls);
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
}
