use crate::failure::failure;
use gh_design_system::{Palette, column, control, icon, label, row, typography};
use gh_rust_frontend::{
    checks::{CheckEntry, CheckStatus},
    dashboard::{CheckDetails, CheckState},
};
use gpui::{App, Div, ElementId, FontWeight, Role, div, prelude::*};

pub fn check_row(
    id: impl Into<ElementId>,
    check: &CheckEntry,
    p: Palette,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    let status = match check.elapsed_seconds() {
        Some(seconds) if seconds >= 60 => {
            format!(
                "{} · {}m {}s",
                check.status.label(),
                seconds / 60,
                seconds % 60
            )
        }
        Some(seconds) => format!("{} · {seconds}s", check.status.label()),
        None => check.status.label().into(),
    };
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
    let (symbol, tint) = match status {
        CheckStatus::Pending => ("clock", p.warning),
        CheckStatus::Passed => ("checkmark", p.success),
        CheckStatus::Failed | CheckStatus::TimedOut | CheckStatus::ActionRequired => {
            ("xmark.circle", p.danger)
        }
        CheckStatus::Skipped => ("forward.end", p.secondary),
        CheckStatus::Cancelled => ("minus.circle", p.secondary),
        CheckStatus::Neutral => ("circle", p.secondary),
        CheckStatus::Incomplete => ("questionmark.circle", p.secondary),
    };
    row().gap_1().children(icon(symbol, tint)).child(label(
        text,
        typography::COMPACT_METADATA,
        tint,
    ))
}

pub fn incomplete(p: Palette) -> Div {
    row()
        .gap_1()
        .children(icon("ellipsis.circle", p.secondary))
        .child(label(
            "Check details are incomplete.",
            typography::BODY,
            p.secondary,
        ))
}

pub fn stale(p: Palette) -> Div {
    row()
        .gap_1()
        .children(icon("clock.arrow.circlepath", p.warning))
        .child(label(
            "Check details may be out of date.",
            typography::BODY,
            p.warning,
        ))
}

pub fn details(
    checks: &CheckState,
    p: Palette,
    open: impl Fn(&str, &mut App) + Clone + 'static,
) -> Div {
    match checks {
        CheckState::Ready(details) => detail_rows(details, p, open),
        CheckState::Stale { last_good, error } => column()
            .child(stale(p))
            .child(label(failure(error), typography::BODY, p.warning))
            .children(
                last_good
                    .as_ref()
                    .map(|details| detail_rows(details, p, open)),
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
) -> Div {
    column()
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
                        .child(check_row("run", &workflow.run, p, open.clone()))
                        .child(
                            column()
                                .pl_3()
                                .border_l_1()
                                .border_color(p.border)
                                .children(workflow.jobs.iter().enumerate().map(
                                    |(job_index, job)| {
                                        check_row(("job", job_index), job, p, open.clone())
                                    },
                                )),
                        )
                }),
        )
        .children(
            details
                .entries
                .iter()
                .enumerate()
                .map(|(index, check)| check_row(("check-link", index), check, p, open.clone())),
        )
}
