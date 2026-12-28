//! The check summary at the top of the Merge status section.
use super::merge::headline;
use super::*;
use crate::state::MergeStatus;
use gh_design_system::{ButtonStyle, button, column, icon, label, row, row_control, typography};
use gpui::{PathBuilder, Rgba, point};
use pull_request_feature_core::checks::{self, CheckGroup};

fn tint(group: CheckGroup, p: Palette) -> Rgba {
    match group {
        CheckGroup::Failing => p.danger,
        CheckGroup::Pending => p.warning,
        CheckGroup::Skipped | CheckGroup::Other => p.secondary,
        CheckGroup::Successful => p.success,
    }
}

/// The share of each result, starting at the top.
fn ring(counts: [usize; 5], p: Palette) -> impl IntoElement {
    let total: usize = counts.iter().sum();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            const RADIUS: f32 = 14.;
            const STEPS: usize = 96;
            let center = bounds.center();
            let mut arc = |from: f32, to: f32, color: Rgba| {
                let mut path = PathBuilder::stroke(px(4.));
                let steps = (((to - from) * STEPS as f32).ceil() as usize).max(1);
                for step in 0..=steps {
                    let turn = from + (to - from) * step as f32 / steps as f32;
                    let (sin, cos) = (std::f32::consts::TAU * turn).sin_cos();
                    let position = center + point(px(RADIUS * sin), px(-RADIUS * cos));
                    if step == 0 {
                        path.move_to(position);
                    } else {
                        path.line_to(position);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            if total == 0 {
                arc(0., 1., p.border);
                return;
            }
            let gap = if counts.contains(&total) { 0. } else { 0.02 };
            let mut start = 0.;
            for group in CheckGroup::ALL {
                let share = counts[group as usize] as f32 / total as f32;
                if share > 0. {
                    arc(start, start + (share - gap).max(0.01), tint(group, p));
                }
                start += share;
            }
        },
    )
    .flex_none()
    .size(px(32.))
}

impl Viewer {
    pub(super) fn checks_block(&self, p: Palette, cx: &App) -> Div {
        let id = self.id;
        let slot = &self.state.checks;
        let rows = &slot.rows.rows;
        let conflicts = self.state.merge_status() == MergeStatus::Conflicts;
        let mut details = Vec::new();
        if !rows.is_empty() {
            details.push(checks::tally(rows));
        }
        let title = if self.state.loading(&Resource::Checks) && !slot.rows.paging.loaded {
            "Loading checks"
        } else {
            checks::headline(slot, conflicts)
        };
        let counts = checks::counts(rows);
        let mut content =
            column()
                .gap_3()
                .child(headline(ring(counts, p), title, &details, p).child(button(
                    "viewer-merge-checks",
                    "View checks",
                    ButtonStyle::Regular,
                    true,
                    p,
                    move |_, cx| {
                        cx.defer(move |cx| {
                            update(id, cx, |view| view.state.select_section(Section::Checks))
                        })
                    },
                )));
        for group in CheckGroup::ALL {
            let count = counts[group as usize];
            if count > 0 {
                content = content.child(self.check_group(group, count, p, cx));
            }
        }
        if slot.rows.paging.next.is_some() {
            content = content.child(row().child(button(
                "viewer-merge-more-checks",
                "Load more checks",
                ButtonStyle::Small,
                !self.state.loading(&Resource::Checks),
                p,
                move |_, cx| {
                    cx.defer(move |cx| update(id, cx, |view| view.state.next(Resource::Checks)))
                },
            )));
        }
        content.children(self.checks_status(p))
    }

    fn check_group(&self, group: CheckGroup, count: usize, p: Palette, cx: &App) -> Div {
        let id = self.id;
        let expanded = self.merge.expanded.contains(&group);
        let noun = if count == 1 { "check" } else { "checks" };
        let title = format!("{count} {} {noun}", group.label());
        let header = row_control(
            ("viewer-merge-check-group", group as usize),
            title.clone(),
            p,
            move |cx| {
                update(id, cx, |view| {
                    if !view.merge.expanded.remove(&group) {
                        view.merge.expanded.insert(group);
                    }
                });
            },
        )
        .role(Role::DisclosureTriangle)
        .aria_expanded(expanded)
        .gap_1()
        .child(icon(
            if expanded {
                "chevron.down"
            } else {
                "chevron.right"
            },
            p.secondary,
        ))
        .child(label(title, typography::BODY, p.foreground));
        let rows = self
            .state
            .checks
            .rows
            .rows
            .iter()
            .enumerate()
            .filter(|(_, check)| expanded && CheckGroup::of(check) == group)
            .map(|(index, check)| {
                crate::actions::row(&self.state, check, index, id, p, commands(cx).failure)
            });
        column().gap_1().child(header).children(rows)
    }
}
