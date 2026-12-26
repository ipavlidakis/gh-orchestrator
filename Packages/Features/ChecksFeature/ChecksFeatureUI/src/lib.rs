#![forbid(unsafe_code)]

pub use checks_feature_core::status_text;
use gh_design_system::{Palette, column, control, icon, inset_row_control, label, row, typography};
use gh_models::{
    checks::{CheckEntry, CheckStatus},
    dashboard::{CheckDetails, CheckState},
};
use gpui::{App, Div, ElementId, FontWeight, Role, div, prelude::*, px};

pub fn check_row(
    id: impl Into<ElementId>,
    check: &CheckEntry,
    p: Palette,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    let status = status_text(check);
    row()
        .items_start()
        .py_1()
        .child(
            column()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    label(check.name.clone(), typography::BODY, p.foreground)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(status_line(check.status, status, p))
                .children(
                    check
                        .context
                        .as_ref()
                        .map(|text| label(text.clone(), typography::COMPACT_METADATA, p.secondary)),
                ),
        )
        .when_some(check.url.clone(), |row, url| {
            row.child(
                control(id, "Open check", p, move |cx| open(&url, cx))
                    .aria_label(format!("Open {}", check.name))
                    .role(Role::Link),
            )
        })
}

pub fn status_line(status: CheckStatus, text: String, p: Palette) -> Div {
    let (_, tint) = status_appearance(status, p);
    row().gap_1().child(status_icon(status, p)).child(label(
        text,
        typography::COMPACT_METADATA,
        tint,
    ))
}

pub fn status_icon(status: CheckStatus, p: Palette) -> impl IntoElement {
    let (symbol, tint) = status_appearance(status, p);
    icon(symbol, tint)
}

fn status_appearance(status: CheckStatus, p: Palette) -> (&'static str, gpui::Rgba) {
    match status {
        CheckStatus::Pending => ("clock", p.warning),
        CheckStatus::Passed => ("checkmark", p.success),
        CheckStatus::Failed | CheckStatus::TimedOut | CheckStatus::ActionRequired => {
            ("xmark.circle", p.danger)
        }
        CheckStatus::Skipped => ("forward.end", p.secondary),
        CheckStatus::Cancelled => ("minus.circle", p.secondary),
        CheckStatus::Neutral => ("circle", p.secondary),
        CheckStatus::Incomplete => ("questionmark.circle", p.secondary),
    }
}

pub fn incomplete(p: Palette) -> Div {
    row()
        .gap_1()
        .child(icon("ellipsis.circle", p.secondary))
        .child(label(
            "Check details are incomplete.",
            typography::BODY,
            p.secondary,
        ))
}

pub fn stale(p: Palette) -> Div {
    row()
        .gap_1()
        .child(icon("clock.arrow.circlepath", p.warning))
        .child(label(
            "Check details may be out of date.",
            typography::BODY,
            p.warning,
        ))
}

pub fn details(
    checks: &CheckState,
    p: Palette,
    failure: fn(&gh_models::dashboard::BackendFailure) -> String,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    present_details(checks, p, failure, open, false)
}

/// Shows single-line job rows in the dashboard's bounded list.
pub fn compact_details(
    checks: &CheckState,
    p: Palette,
    failure: fn(&gh_models::dashboard::BackendFailure) -> String,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    present_details(checks, p, failure, open, true)
}

fn present_details(
    checks: &CheckState,
    p: Palette,
    failure: fn(&gh_models::dashboard::BackendFailure) -> String,
    open: impl Fn(&str, &mut App) + Clone + 'static,
    compact: bool,
) -> Div {
    match checks {
        CheckState::Ready(details) => detail_rows(details, p, open, compact),
        CheckState::Stale { last_good, error } => column()
            .child(stale(p))
            .child(label(failure(error), typography::BODY, p.warning))
            .children(
                last_good
                    .as_ref()
                    .map(|details| detail_rows(details, p, open, compact)),
            ),
        CheckState::Loading => label("Loading check details…", typography::BODY, p.secondary),
        CheckState::Failed(error) => label(failure(error), typography::BODY, p.warning),
        CheckState::Collapsed | CheckState::Unavailable => label(
            "Check details are unavailable. Refresh to try again.",
            typography::BODY,
            p.secondary,
        ),
    }
}

fn detail_rows(
    details: &CheckDetails,
    p: Palette,
    open: impl Fn(&str, &mut App) + Clone + 'static,
    compact: bool,
) -> Div {
    let render = |id: ElementId, check: &CheckEntry| {
        if compact {
            compact_row(id, check, p, open.clone())
        } else {
            check_row(id, check, p, open.clone())
        }
    };
    column()
        .when(compact, |body| body.gap_0())
        .when(!details.is_complete, |body| body.child(incomplete(p)))
        .when(
            details.entries.is_empty() && details.workflows.is_empty(),
            |body| {
                body.child(label(
                    "No check details are available.",
                    typography::BODY,
                    p.secondary,
                ))
            },
        )
        .children(
            details
                .workflows
                .iter()
                .enumerate()
                .map(|(index, workflow)| {
                    div()
                        .id(("workflow", index))
                        .child(render("run".into(), &workflow.run))
                        .child(
                            column()
                                .pl_3()
                                .border_l_1()
                                .border_color(p.border)
                                .children(workflow.jobs.iter().enumerate().map(
                                    |(job_index, job)| render(("job", job_index).into(), job),
                                )),
                        )
                }),
        )
        .children(
            details
                .entries
                .iter()
                .enumerate()
                .map(|(index, check)| render(("check-link", index).into(), check)),
        )
}

fn compact_row(
    id: ElementId,
    check: &CheckEntry,
    p: Palette,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    let (symbol, tint) = status_appearance(check.status, p);
    let status = status_text(check);
    let duration = check.elapsed_seconds().map(|seconds| {
        if seconds < 60 {
            format!("{seconds}s")
        } else {
            format!("{}m {}s", seconds / 60, seconds % 60)
        }
    });
    let content = row()
        .w_full()
        .gap_1()
        .child(icon(symbol, tint))
        .child(
            label(check.name.clone(), 11.5, p.foreground)
                .flex_1()
                .truncate(),
        )
        .when_some(duration, |row, duration| {
            row.child(label(duration, 11., p.secondary))
        });
    if let Some(url) = check.url.clone() {
        div().child(
            inset_row_control(id, "", "check-link", p, move |cx| open(&url, cx))
                .aria_label(format!("Open {}, {status}", check.name))
                .role(Role::Link)
                .min_h(px(24.))
                .border_color(p.border.opacity(0.))
                .px_2()
                .child(
                    content.child(
                        div()
                            .invisible()
                            .group_hover("check-link", |style| style.visible())
                            .child(icon("arrow.up.right", p.secondary)),
                    ),
                ),
        )
    } else {
        div().child(
            content
                .min_h(px(24.))
                .px_2()
                .id(id)
                .aria_label(format!("{}, {status}", check.name)),
        )
    }
}
