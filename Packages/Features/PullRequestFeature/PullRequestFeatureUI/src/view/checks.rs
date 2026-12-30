use super::*;
use gh_design_system::typography;
use gh_models::checks::CheckStatus;
use pull_request_feature_core::{
    actions::workflow_run,
    checks::{CheckGroup, counts},
};

impl Viewer {
    pub(super) fn checks_status(&self, p: Palette) -> Vec<Div> {
        let id = self.id;
        let checks = &self.state.checks.rows;
        let mut statuses = Vec::new();
        if self.state.loading(&Resource::Checks) {
            let text = if self.state.has_data(&Resource::Checks) {
                "Updating checks…"
            } else {
                "Loading checks…"
            };
            statuses.push(gh_design_system::progress_line(
                "viewer-checks-loading",
                text,
                self.state.has_data(&Resource::Checks),
                typography::BODY,
                p.secondary,
            ));
        }
        if let Some(error) = self.state.errors.get(&Resource::Checks) {
            if checks.paging.loaded {
                statuses.push(checks_feature_ui::stale(p));
            }
            statuses.push(gh_design_system::alert_line(
                "viewer-checks-failure",
                error.clone(),
                typography::BODY,
                p.warning,
            ));
            statuses.push(gpui::div().child(gh_design_system::control(
                "viewer-retry-checks",
                "Refresh checks",
                p,
                move |cx| update(id, cx, |view| view.state.refresh_checks()),
            )));
        }
        statuses
    }

    fn checks_summary(&self, p: Palette) -> Div {
        let mut header = gh_design_system::row().gap_3().flex_wrap();
        if let Some(head) = &self.state.checks.head {
            header = header.child(gh_design_system::label(
                format!("Commit {}", head.chars().take(7).collect::<String>()),
                typography::METADATA,
                p.secondary,
            ));
        }
        let checks = &self.state.checks.rows;
        let mut content = gh_design_system::column().gap_3();
        if checks.rows.is_empty() {
            content = content.child(header);
        } else {
            let statuses = [
                (CheckStatus::Failed, "failed", p.danger, CheckGroup::Failing),
                (
                    CheckStatus::Passed,
                    "passed",
                    p.success,
                    CheckGroup::Successful,
                ),
                (
                    CheckStatus::Pending,
                    "pending",
                    p.warning,
                    CheckGroup::Pending,
                ),
                (
                    CheckStatus::Skipped,
                    "skipped",
                    p.secondary,
                    CheckGroup::Skipped,
                ),
                (
                    CheckStatus::Incomplete,
                    "other",
                    p.secondary,
                    CheckGroup::Other,
                ),
            ];
            let counts = counts(&checks.rows);
            if checks.paging.next.is_some() {
                header = header.child(gh_design_system::label(
                    "Loaded checks",
                    typography::METADATA,
                    p.secondary,
                ));
            }
            let mut progress = div()
                .flex()
                .gap(px(1.))
                .h(px(6.))
                .rounded_full()
                .overflow_hidden();
            for (status, label, tint, group) in statuses {
                let count = counts[group as usize];
                if count > 0 {
                    header = header.child(checks_feature_ui::status_line(
                        status,
                        format!("{count} {label}"),
                        p,
                    ));
                    progress = progress.child(
                        div()
                            .flex_basis(px(0.))
                            .flex_grow(count as f32)
                            .h_full()
                            .bg(tint),
                    );
                }
            }
            content = content.child(header).child(progress);
        }
        if let Some(state) = self.state.checks.rollup_state.as_deref() {
            let verdict = gh_models::checks::CheckStatus::from_github(state, None);
            content = content.child(checks_feature_ui::status_line(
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
            content = content.child(checks_feature_ui::incomplete(p));
        }
        content.children(self.checks_status(p))
    }

    pub(super) fn checks_sidebar(&self, p: Palette) -> impl IntoElement {
        gh_design_system::Sidebar::surface(p, 260.)
            .id("viewer-checks-sidebar")
            .border_l_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .child(
                gh_design_system::column()
                    .p_4()
                    .gap_3()
                    .child(gh_design_system::label(
                        "Check summary",
                        typography::SECTION_TITLE,
                        p.foreground,
                    ))
                    .child(self.checks_summary(p)),
            )
    }

    pub(super) fn checks_panel(&self, p: Palette, cx: &App) -> impl IntoElement {
        let id = self.id;
        let checks = &self.state.checks.rows;
        let mut content = gh_design_system::column()
            .px_5()
            .py_6()
            .gap_3()
            .max_w(px(800.))
            .w_full()
            .child(gh_design_system::label(
                "Checks",
                typography::DISPLAY_TITLE,
                p.foreground,
            ))
            .when(!self.show_sidebar, |column| {
                column.child(self.checks_summary(p))
            });
        let visible = if self.show_all_checks {
            checks.rows.len()
        } else {
            checks.rows.len().min(4)
        };
        let mut groups = Vec::<(String, Vec<Div>)>::new();
        for (index, check) in checks.rows.iter().take(visible).enumerate() {
            let provider = check
                .check_suite
                .as_ref()
                .and_then(|suite| suite.app.as_ref())
                .and_then(|app| app.slug.as_deref());
            let title = match workflow_run(&self.state, check) {
                Some((run, Some(attempt))) => {
                    format!("GitHub Actions · Run {run} · Attempt {attempt}")
                }
                Some((run, None)) => format!("GitHub Actions · Run {run}"),
                None => match provider {
                    Some("github-actions") => "GitHub Actions".into(),
                    Some(provider) => provider.into(),
                    None => "Other checks".into(),
                },
            };
            let row = crate::actions::row(&self.state, check, index, id, p, commands(cx).failure);
            if let Some((_, rows)) = groups.iter_mut().find(|(name, _)| *name == title) {
                rows.push(row);
            } else {
                groups.push((title, vec![row]));
            }
        }
        content = content.children(groups.into_iter().map(|(title, rows)| {
            let heading = gh_design_system::row()
                .gap_2()
                .child(gh_design_system::icon("checklist", p.secondary))
                .child(
                    gh_design_system::label(title, typography::SECTION_TITLE, p.foreground)
                        .flex_1(),
                )
                .child(gh_design_system::label(
                    format!("{} shown", rows.len()),
                    typography::METADATA,
                    p.secondary,
                ));
            gh_design_system::column().gap_2().child(heading).child(
                gh_design_system::column()
                    .gap_0()
                    .py_1()
                    .rounded(px(gh_design_system::radius::SETTINGS_CARD))
                    .overflow_hidden()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .children(rows),
            )
        }));
        let mut disclosure = gh_design_system::row().gap_2();
        if checks.rows.len() > 4 {
            let title = if self.show_all_checks {
                "Show fewer checks".into()
            } else {
                format!("Show {} more checks", checks.rows.len() - visible)
            };
            disclosure = disclosure.child(gh_design_system::control(
                "viewer-check-disclosure",
                title,
                p,
                move |cx| update(id, cx, |view| view.show_all_checks = !view.show_all_checks),
            ));
        }
        if checks.paging.next.is_some() {
            disclosure = disclosure.child(gh_design_system::control(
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
        if checks.rows.len() > 4 || checks.paging.next.is_some() {
            content = content.child(disclosure);
        }
        div()
            .id("viewer-checks-panel")
            .bg(p.content)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.checks_scroll)
            .child(div().flex().justify_center().child(content))
    }
}
