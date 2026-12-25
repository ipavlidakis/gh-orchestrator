use super::{Action, Host};
use gh_design_system::{Palette, card, chip, control, label, row, toggled};
use gh_models::dashboard::{CheckState, CheckVerdict, DashboardRow, Mergeability, ReviewVerdict};
use gpui::{Div, FontWeight, Rgba, Role, prelude::*, px};

pub(super) fn pull_request<H: Host>(
    pr: &DashboardRow,
    checks: Option<&CheckState>,
    p: Palette,
) -> impl IntoElement {
    let title_address = pr.address.clone();
    let check_address = pr.address.clone();
    let review_address = pr.address.clone();
    let (verdict, tint) = verdict(pr.verdict, p);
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
        let minutes = (H::now_ms().saturating_sub(updated) / 60_000).max(0);
        metadata.push_str(&format!("   ·   Updated {minutes} min ago"));
    }
    card(p)
        .id(format!("pr-{}", pr.address.number))
        .child(
            control("title", pr.title.clone(), p, move |cx| {
                H::act(Action::OpenPullRequest(title_address.clone()), cx)
            })
            .role(Role::Link)
            .justify_start()
            .border_color(p.card)
            .text_color(p.accent)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .px_0(),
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
                .child(toggled(
                    control("checks", verdict, p, move |cx| {
                        H::act(Action::ToggleChecks(check_address.clone()), cx)
                    })
                    .flex_1()
                    .justify_start()
                    .text_color(tint),
                    checks.is_some(),
                    Role::Button,
                ))
                .child(
                    control("review-comments", "Review comments", p, move |cx| {
                        H::act(Action::OpenReviewComments(review_address.clone()), cx)
                    })
                    .aria_label(format!("Review comments on {}", pr.title))
                    .role(Role::Link),
                ),
        )
        .when_some(checks, |card, checks| {
            card.child(check_details::<H>(checks, p))
        })
}

fn check_details<H: Host>(checks: &CheckState, p: Palette) -> Div {
    checks_feature_ui::details(checks, p, H::failure, |url, cx| {
        H::act(Action::OpenGitHub(url.to_owned()), cx);
    })
}

fn verdict(value: CheckVerdict, p: Palette) -> (&'static str, Rgba) {
    match value {
        CheckVerdict::Pending => ("Checks pending", p.warning),
        CheckVerdict::Passed => ("Checks passed", p.success),
        CheckVerdict::Failed => ("Checks failed", p.danger),
        CheckVerdict::Missing => ("No checks", p.secondary),
        CheckVerdict::Withheld => ("Checks unavailable", p.secondary),
    }
}
