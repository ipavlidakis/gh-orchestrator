use super::{Action, Host};
use gh_design_system::{Palette, column, control, icon, label, row};
use gh_models::dashboard::{
    CheckVerdict, DashboardRow, Mergeability, PullRequestLabel, ReviewVerdict,
};
use gh_models::time::relative_age;
use gpui::{Div, FontWeight, PathBuilder, Rgba, Role, canvas, div, point, prelude::*, px, rgb};

/// One pull request in the order GitHub's list uses: state, title and labels,
/// then a metadata line with the review state and the check count.
pub(super) fn pull_request<H: Host>(
    host: H,
    pr: &DashboardRow,
    first: bool,
    last: bool,
    p: Palette,
) -> impl IntoElement {
    let open = |action: fn(gh_models::dashboard::PullRequestAddress) -> Action| {
        let (host, address) = (host.clone(), pr.address.clone());
        move |cx: &mut gpui::App| host.act(action(address.clone()), cx)
    };
    let quiet = p.card.opacity(0.);
    let mut opened = format!("#{}", pr.address.number);
    if let Some(author) = &pr.author {
        opened.push_str(&format!(" · {author}"));
    }
    if let Some(created) = pr.created_at_ms {
        opened.push_str(&format!(" opened {}", relative_age(H::now_ms(), created)));
    }
    let review = match pr.review {
        ReviewVerdict::None => None,
        ReviewVerdict::Required => Some(("Review required", p.secondary)),
        ReviewVerdict::Approved => Some(("Approved", p.success)),
        ReviewVerdict::ChangesRequested => Some(("Changes requested", p.danger)),
    };
    let conflicts =
        (pr.mergeability == Mergeability::Conflicting).then_some(("Conflicts", p.danger));
    let (state, tint) = if pr.is_draft {
        ("Draft", p.secondary)
    } else {
        ("Open", p.success)
    };
    let mut metadata = vec![label(opened, 11.5, p.secondary).truncate()];
    if pr.is_draft {
        metadata.push(label("Draft", 11.5, p.secondary));
    }
    metadata.extend(
        [review, conflicts]
            .into_iter()
            .flatten()
            .map(|(text, color)| label(text, 11.5, color)),
    );
    if let Some((text, name, symbol, tint)) = checks(pr, p) {
        metadata.push(
            div().child(
                control("checks", "", p, open(Action::OpenChecks))
                    .aria_label(name)
                    .role(Role::Link)
                    .min_h(px(20.))
                    .px_0()
                    .border_color(quiet)
                    .child(icon(symbol, tint))
                    .child(label(text, 11.5, p.secondary).ml(px(3.)).underline()),
            ),
        );
    }
    let count = metadata.len();
    row()
        .items_start()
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
            div()
                .id("state")
                .role(Role::Image)
                .aria_label(state)
                .pt(px(2.))
                .child(symbol(pr.is_draft, tint)),
        )
        .child(
            column()
                .gap(px(2.))
                .flex_1()
                .min_w_0()
                .child(
                    row()
                        .w_full()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            control("title", "", p, open(Action::OpenPullRequest))
                                .aria_label(pr.title.clone())
                                .role(Role::Link)
                                .justify_start()
                                .max_w_full()
                                .min_h(px(20.))
                                .px_0()
                                .border_color(quiet)
                                .child(
                                    label(pr.title.clone(), 13., p.foreground)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .min_w_0()
                                        .line_clamp(2),
                                ),
                        )
                        .children(pr.labels.iter().map(tag)),
                )
                .child(row().w_full().flex_wrap().gap_0().children(
                    metadata.into_iter().enumerate().map(|(index, item)| {
                        // The separator stays with the item before it when the line wraps.
                        row()
                            .gap_0()
                            .max_w_full()
                            .child(item)
                            .when(index + 1 < count, |row| {
                                row.child(label(" · ", 11.5, p.secondary).whitespace_nowrap())
                            })
                    }),
                )),
        )
        .when(pr.comments > 0, |row| {
            row.child(
                control("comments", "", p, open(Action::OpenReviewComments))
                    .aria_label(format!("{} comments on {}", pr.comments, pr.title))
                    .role(Role::Link)
                    .min_h(px(20.))
                    .px_0()
                    .border_color(quiet)
                    .child(icon("bubble.left", p.secondary))
                    .child(label(pr.comments.to_string(), 11.5, p.secondary).ml(px(3.))),
            )
        })
}

/// Visible text, accessible name, symbol and tint of the link to the Checks page.
fn checks(pr: &DashboardRow, p: Palette) -> Option<(String, String, &'static str, Rgba)> {
    let (name, symbol, tint) = match pr.verdict {
        CheckVerdict::Pending => ("Checks pending", "clock", p.warning),
        CheckVerdict::Passed => ("Checks passed", "checkmark", p.success),
        CheckVerdict::Failed => ("Checks failed", "xmark", p.danger),
        CheckVerdict::Withheld => ("Checks unavailable", "questionmark.circle", p.secondary),
        CheckVerdict::Missing => return None,
    };
    Some(match pr.tally {
        Some(tally) => (
            format!("{}/{}", tally.passed, tally.total),
            format!("{name}, {} of {}", tally.passed, tally.total),
            symbol,
            tint,
        ),
        None => ("Checks".into(), name.into(), symbol, tint),
    })
}

/// GitHub's pull request symbol, which has no SF Symbols equivalent. A draft has a
/// dotted incoming branch.
fn symbol(draft: bool, tint: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let mut paths = vec![vec![at(4., 5.5), at(4., 10.5)]];
            if draft {
                paths.push(vec![at(12., 3.), at(12., 4.5)]);
                paths.push(vec![at(12., 7.), at(12., 8.5)]);
            } else {
                paths.push(vec![at(12., 10.5), at(12., 5.5), at(10.5, 4.), at(8., 4.)]);
                paths.push(vec![at(10., 2.), at(8., 4.), at(10., 6.)]);
            }
            let circle = |x, y| {
                (0..=16)
                    .map(|step| {
                        let angle = std::f32::consts::TAU * step as f32 / 16.;
                        at(x + 1.75 * angle.cos(), y + 1.75 * angle.sin())
                    })
                    .collect()
            };
            paths.extend([circle(4., 3.75), circle(4., 12.25), circle(12., 12.25)]);
            for points in paths {
                let mut path = PathBuilder::stroke(px(1.4));
                path.move_to(points[0]);
                for point in &points[1..] {
                    path.line_to(*point);
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, tint);
                }
            }
        },
    )
    .size(px(16.))
}

fn tag(tag: &PullRequestLabel) -> Div {
    label(tag.name.clone(), 11., label_text(tag.color))
        .font_weight(FontWeight::MEDIUM)
        .max_w_full()
        .truncate()
        .px(px(7.))
        .rounded_full()
        .bg(rgb(tag.color))
}

/// Black or white, whichever GitHub picks for a label of this color.
fn label_text(color: u32) -> Rgba {
    let [_, red, green, blue] = color.to_be_bytes().map(f32::from);
    let lightness = (red * 0.2126 + green * 0.7152 + blue * 0.0722) / 255.;
    rgb(if lightness > 0.453 {
        0x000000
    } else {
        0xffffff
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_text_matches_github_on_its_default_labels() {
        for (color, text) in [
            (0xd73a4a, 0xffffff),
            (0xa2eeef, 0x000000),
            (0x0075ca, 0xffffff),
        ] {
            assert_eq!(label_text(color), rgb(text), "{color:06x}");
        }
    }
}
