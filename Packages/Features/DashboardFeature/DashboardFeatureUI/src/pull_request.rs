use super::{Action, Host};
use gh_design_system::{Palette, chip, column, control, icon, label, row};
use gh_models::dashboard::{CheckState, CheckVerdict, DashboardRow, Mergeability, ReviewVerdict};
use gh_models::time::relative_age;
use gpui::{Div, FontWeight, Rgba, Role, prelude::*, px};

pub(super) fn pull_request<H: Host>(
    host: H,
    pr: &DashboardRow,
    checks: Option<&CheckState>,
    first: bool,
    last: bool,
    p: Palette,
) -> impl IntoElement {
    let title_host = host.clone();
    let checks_host = host.clone();
    let review_host = host.clone();
    let title_address = pr.address.clone();
    let check_address = pr.address.clone();
    let review_address = pr.address.clone();
    let (verdict, symbol, tint) = verdict(pr.verdict, p);
    let review = match pr.review {
        ReviewVerdict::None => ("No reviews", p.secondary),
        ReviewVerdict::Required => ("Review required", p.warning),
        ReviewVerdict::Approved => ("Approved", p.success),
        ReviewVerdict::ChangesRequested => ("Changes requested", p.danger),
    };
    let conflicts = match pr.mergeability {
        Mergeability::Conflicting => ("Conflicts", p.danger),
        Mergeability::Mergeable => ("No conflicts", p.success),
        Mergeability::Unknown => ("Checking conflicts", p.secondary),
    };
    let mut metadata = format!("#{}", pr.address.number);
    if let Some(author) = &pr.author {
        metadata.push_str(&format!("   ·   by @{author}"));
    }
    if let Some(updated) = pr.updated_at_ms {
        metadata.push_str(&format!(
            "   ·   Updated {}",
            relative_age(H::now_ms(), updated)
        ));
    }
    let quiet = p.card.opacity(0.);
    column()
        .gap_1()
        .px_3()
        .py_2()
        .bg(p.card)
        .border_x_1()
        .border_b_1()
        .border_color(p.border)
        .when(first, |row| row.border_t_1().rounded_t(px(9.)))
        .when(last, |row| row.rounded_b(px(9.)))
        .id(format!("pr-{}", pr.address.number))
        .child(
            control("title", "", p, move |cx| {
                title_host.act(Action::OpenPullRequest(title_address.clone()), cx)
            })
            .aria_label(pr.title.clone())
            .role(Role::Link)
            .justify_start()
            .border_color(quiet)
            .text_color(p.accent)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .px_0()
            .child(label(pr.title.clone(), 14., p.accent).truncate()),
        )
        .child(label(metadata, 11.5, p.secondary))
        .child(
            row()
                .child(chip(
                    if pr.is_draft { "Draft" } else { "Open" },
                    p.secondary,
                ))
                .child(chip(review.0, review.1))
                .child(chip(conflicts.0, conflicts.1)),
        )
        .child(
            row()
                .child(
                    control("checks", "", p, move |cx| {
                        checks_host.act(Action::ToggleChecks(check_address.clone()), cx)
                    })
                    .aria_label(verdict)
                    .aria_expanded(checks.is_some())
                    .flex_1()
                    .justify_start()
                    .border_color(quiet)
                    .gap_1()
                    .px_0()
                    .child(icon(symbol, tint))
                    .child(label(verdict, 11.5, tint).truncate())
                    .child(icon(
                        if checks.is_some() {
                            "chevron.up"
                        } else {
                            "chevron.down"
                        },
                        p.secondary,
                    )),
                )
                .child(
                    control("review-comments", "", p, move |cx| {
                        review_host.act(Action::OpenReviewComments(review_address.clone()), cx)
                    })
                    .aria_label(format!("Review comments on {}", pr.title))
                    .role(Role::Link)
                    .border_color(quiet)
                    .gap_1()
                    .child(icon("bubble.left", p.secondary))
                    .child(label("Review comments", 11.5, p.secondary)),
                ),
        )
        .when_some(checks, |card, checks| {
            card.child(check_details(host, checks, p))
        })
}

fn check_details<H: Host>(host: H, checks: &CheckState, p: Palette) -> Div {
    checks_feature_ui::compact_details(checks, p, H::failure, move |url, cx| {
        host.act(Action::OpenGitHub(url.to_owned()), cx);
    })
}

fn verdict(value: CheckVerdict, p: Palette) -> (&'static str, &'static str, Rgba) {
    match value {
        CheckVerdict::Pending => ("Checks pending", "clock", p.warning),
        CheckVerdict::Passed => ("Checks passed", "checkmark", p.success),
        CheckVerdict::Failed => ("Checks failed", "xmark.circle", p.danger),
        CheckVerdict::Missing => ("No checks", "minus.circle", p.secondary),
        CheckVerdict::Withheld => ("Checks unavailable", "questionmark.circle", p.secondary),
    }
}
