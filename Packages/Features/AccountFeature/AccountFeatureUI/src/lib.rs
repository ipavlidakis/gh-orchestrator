#![forbid(unsafe_code)]

mod github_cli;

use account_feature_core::{BackendStatus, GitHubCliFailure};
use gh_design_system::{
    Palette, alert_line, column, control, label, live_alert, row, status_line, typography,
};
use gh_models::dashboard::BackendFailure;
use gpui::{App, Div, FontWeight, prelude::*};

/// The connection state shown above the dashboard. A connected account needs no panel.
pub fn auth_panel(
    status: &BackendStatus,
    cli_failure: Option<GitHubCliFailure>,
    p: Palette,
    reconnect: impl Fn(&mut App) + Clone + 'static,
    failure: fn(&BackendFailure) -> String,
) -> Option<Div> {
    let section = column();
    let retry = |title| row().child(control("retry-login", title, p, reconnect));
    Some(match status {
        BackendStatus::Starting => section.child(status_line(
            "account-status",
            "Connecting to the GitHub service…",
            12.5,
            p.secondary,
        )),
        BackendStatus::SignedOut => section
            .child(alert_line(
                "account-status",
                github_cli::message(cli_failure),
                12.5,
                p.warning,
            ))
            .child(retry("Try again")),
        BackendStatus::Ready(_) => return None,
        BackendStatus::Reconnecting(_) => section.child(status_line(
            "account-status",
            "Reconnecting to the GitHub service…",
            12.5,
            p.warning,
        )),
        BackendStatus::Failed(error) => section
            .child(alert_line(
                "account-status",
                failure(error),
                12.5,
                p.warning,
            ))
            .child(retry("Reconnect")),
    })
}

/// Settings presentation of the same state and action.
pub fn settings_account(
    status: &BackendStatus,
    account: Option<&str>,
    cli_failure: Option<GitHubCliFailure>,
    p: Palette,
    reconnect: impl Fn(&mut App) + Clone + 'static,
    failure: fn(&BackendFailure) -> String,
) -> Div {
    use gh_design_system::{ButtonStyle, button, form_group, form_row, icon};
    use gpui::px;

    let rows = match status {
        BackendStatus::SignedOut => vec![live_alert(
            "settings-account-status",
            github_cli::message(cli_failure),
            form_row(
                "GitHub CLI is not connected",
                Some(github_cli::message(cli_failure).into()),
                button(
                    "retry-login",
                    "Try Again",
                    ButtonStyle::Primary,
                    true,
                    p,
                    move |_, cx| reconnect(cx),
                ),
                p,
            ),
        )],
        BackendStatus::Ready(_) => {
            let avatar = row()
                .ml(px(14.))
                .size(px(32.))
                .justify_center()
                .rounded_full()
                .bg(p.accent.opacity(0.13));
            let avatar = match account {
                Some(name) => {
                    let initials: String = name
                        .split(['-', '_'])
                        .filter_map(|part| part.chars().next())
                        .take(2)
                        .flat_map(char::to_uppercase)
                        .collect();
                    avatar.child(
                        label(initials, typography::METADATA, p.accent)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                }
                None => avatar.child(icon("person.fill", p.accent)),
            };
            vec![
                row().gap_0().child(avatar).child(
                    form_row(
                        account.map_or_else(
                            || "Signed in to GitHub".into(),
                            |name| format!("Signed in as @{name}"),
                        ),
                        Some("github.com · GitHub CLI".into()),
                        button(
                            "retry-login",
                            "Reconnect",
                            ButtonStyle::Regular,
                            true,
                            p,
                            move |_, cx| reconnect(cx),
                        ),
                        p,
                    )
                    .flex_1()
                    .min_w_0(),
                ),
            ]
        }
        _ => auth_panel(status, cli_failure, p, reconnect, failure)
            .map(|section| section.p_3())
            .into_iter()
            .collect(),
    };
    let footer = matches!(status, BackendStatus::SignedOut | BackendStatus::Ready(_))
        .then(|| github_cli::FOOTER.into());
    form_group("Account", rows, footer, p)
}
