use super::*;

impl Viewer {
    pub(super) fn checks_panel(&self, p: Palette, cx: &App) -> impl IntoElement {
        let id = self.id;
        let mut content = gh_design_system::column()
            .p_5()
            .gap_3()
            .max_w(px(840.))
            .w_full()
            .child(gh_design_system::label(
                "Checks",
                gh_design_system::typography::DISPLAY_TITLE,
                p.foreground,
            ))
            .children(self.state.checks.head.as_ref().map(|head| {
                gh_design_system::label(
                    format!("Commit {}", head.chars().take(7).collect::<String>()),
                    gh_design_system::typography::METADATA,
                    p.secondary,
                )
            }));
        let checks = &self.state.checks.rows;
        if let Some(state) = self.state.checks.rollup_state.as_deref() {
            let verdict = gh_models::checks::CheckStatus::from_github(state, None);
            content = content.child((commands(cx).status_line)(
                verdict,
                format!("Combined checks · {}", verdict.label()),
                p,
            ));
        } else if checks.paging.loaded && checks.rows.is_empty() && checks.paging.next.is_none() {
            content = content.child(gh_design_system::label(
                "No checks reported",
                gh_design_system::typography::SECTION_TITLE,
                p.secondary,
            ));
        } else if checks.paging.loaded {
            content = content.child(gh_design_system::label(
                "Combined verdict unavailable",
                gh_design_system::typography::BODY,
                p.secondary,
            ));
        }
        if checks.paging.next.is_some() {
            content = content.child((commands(cx).incomplete)(p));
        }
        if self.state.loading(&Resource::Checks) {
            let text = if checks.paging.loaded {
                "Updating checks…"
            } else {
                "Loading checks…"
            };
            content = content.child(gh_design_system::label(
                text,
                gh_design_system::typography::BODY,
                p.secondary,
            ));
        }
        if let Some(error) = self.state.errors.get(&Resource::Checks) {
            if checks.paging.loaded {
                content = content.child((commands(cx).stale)(p));
            }
            content = content
                .child(gh_design_system::label(
                    error.clone(),
                    gh_design_system::typography::BODY,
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
            content = content.child(crate::actions::row(&self.state, check, index, id, p, cx));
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
            .flex_1()
            .min_h_0()
            .bg(p.content)
            .overflow_y_scroll()
            .child(div().flex().justify_center().child(content))
    }
}
