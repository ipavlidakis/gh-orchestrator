#![forbid(unsafe_code)]

pub use checks_feature_core::status_text;
use gh_design_system::{Palette, icon, label, row, typography};
use gh_models::checks::CheckStatus;
use gpui::{Div, prelude::*};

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
