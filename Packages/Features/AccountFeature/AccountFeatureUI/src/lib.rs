#![forbid(unsafe_code)]

mod github_cli;

use account_feature_core::{AccountAccess, AccountAction, BackendStatus, GitHubCliStatus};
use gh_design_system::{Palette, column, control, label, row, typography};
use gh_models::dashboard::BackendFailure;
use gpui::{App, Div, FontWeight, prelude::*};

pub fn auth_panel(
    status: &BackendStatus,
    account: Option<&str>,
    access: AccountAccess,
    p: Palette,
    settings: bool,
    act: impl Fn(AccountAction, &mut App) + Clone + 'static,
    failure: fn(&BackendFailure) -> String,
) -> Option<Div> {
    let section = column();
    let cli_available = access.cli == Some(GitHubCliStatus::Available);
    // Settings shows this choice in its own row.
    let use_cli = (!settings && !access.uses_cli() && cli_available).then(|| {
        let act = act.clone();
        control("use-github-cli", "Use GitHub CLI account", p, move |cx| {
            act(AccountAction::UseGitHubCli, cx)
        })
    });
    Some(match status {
        BackendStatus::Starting => section.child(label(
            "Connecting to the GitHub service…",
            12.5,
            p.secondary,
        )),
        BackendStatus::NotConfigured => section
            .child(
                label("GitHub sign-in is unavailable", 13., p.foreground)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(label(
                "This build has no GitHub OAuth client configured.",
                12.5,
                p.secondary,
            ))
            .children(use_cli.map(|button| row().child(button))),
        BackendStatus::SignedOut if access.uses_cli() => {
            let reconnect = act.clone();
            section
                .child(label(github_cli::message(access.cli), 12.5, p.warning))
                .child(
                    row()
                        .child(control("retry-login", "Reconnect", p, move |cx| {
                            reconnect(AccountAction::Reconnect, cx)
                        }))
                        .when(access.oauth_configured, |line| {
                            line.child(control("sign-in", "Sign in with GitHub", p, move |cx| {
                                act(AccountAction::SignIn, cx)
                            }))
                        }),
                )
        }
        BackendStatus::SignedOut => section
            .child(label(
                "Sign in to GitHub to see your pull requests.",
                12.5,
                p.secondary,
            ))
            .child(row().children(use_cli).child(control(
                "sign-in",
                "Sign in with GitHub",
                p,
                move |cx| act(AccountAction::SignIn, cx),
            ))),
        BackendStatus::Authorizing {
            user_code,
            verification_url,
        } => {
            let code = user_code.clone();
            let url = verification_url.clone();
            let copy = act.clone();
            let open = act.clone();
            section
                .child(label(
                    if code.is_empty() {
                        "Requesting a device code…"
                    } else {
                        "Enter this code on GitHub."
                    },
                    12.5,
                    p.secondary,
                ))
                .when(!code.is_empty(), |section| {
                    section
                        .child(
                            label(code.clone(), 20., p.foreground)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            row()
                                .child(control("copy-code", "Copy code", p, move |cx| {
                                    copy(AccountAction::CopyCode(code.clone()), cx)
                                }))
                                .child(control("open-device-page", "Open GitHub", p, move |cx| {
                                    open(AccountAction::OpenVerificationPage(url.clone()), cx)
                                })),
                        )
                })
                .child(row().child(control("cancel-login", "Cancel", p, move |cx| {
                    act(AccountAction::CancelSignIn, cx)
                })))
        }
        BackendStatus::Ready(_) => {
            if !settings {
                return None;
            }
            section
                .child(label(
                    account.map_or_else(
                        || "Signed in to GitHub".into(),
                        |name| format!("Signed in as @{name}"),
                    ),
                    13.,
                    p.foreground,
                ))
                .child(row().child(control("sign-out", "Sign out", p, move |cx| {
                    act(AccountAction::SignOut, cx)
                })))
        }
        BackendStatus::Reconnecting(_) => section.child(label(
            "Reconnecting to the GitHub service…",
            12.5,
            p.warning,
        )),
        BackendStatus::Failed(error) => {
            let reconnect = act.clone();
            section.child(label(failure(error), 12.5, p.warning)).child(
                row()
                    .child(control("retry-login", "Reconnect", p, move |cx| {
                        reconnect(AccountAction::Reconnect, cx)
                    }))
                    .when(access.oauth_configured, |line| {
                        line.child(control("sign-in", "Sign in with GitHub", p, move |cx| {
                            act(AccountAction::SignIn, cx)
                        }))
                    }),
            )
        }
    })
}

/// Settings presentation of the same typed actions used by the dashboard.
pub fn settings_account(
    status: &BackendStatus,
    account: Option<&str>,
    access: AccountAccess,
    p: Palette,
    act: impl Fn(AccountAction, &mut App) + Clone + 'static,
    failure: fn(&BackendFailure) -> String,
) -> Div {
    use gh_design_system::{ButtonStyle, button, form_group, form_row, icon};
    use gpui::px;

    let action = |id, title, style, value: AccountAction| {
        let act = act.clone();
        button(id, title, style, true, p, move |_, cx| {
            act(value.clone(), cx)
        })
    };
    let recommended = access.cli == Some(GitHubCliStatus::Available);
    let oauth_row = |title: &'static str, detail: &'static str, style| {
        form_row(
            title,
            Some(detail.into()),
            action(
                "sign-in",
                "Sign in with GitHub",
                style,
                AccountAction::SignIn,
            ),
            p,
        )
    };
    let mut rows = match status {
        BackendStatus::SignedOut if access.uses_cli() => {
            let mut rows = vec![
                form_row(
                    "GitHub CLI is not connected",
                    Some(github_cli::message(access.cli).into()),
                    action(
                        "retry-login",
                        "Reconnect",
                        ButtonStyle::Primary,
                        AccountAction::Reconnect,
                    ),
                    p,
                ),
                form_row(
                    "Stop using GitHub CLI",
                    Some(github_cli::DISCONNECT.into()),
                    action(
                        "sign-out",
                        "Disconnect",
                        ButtonStyle::Regular,
                        AccountAction::SignOut,
                    ),
                    p,
                ),
            ];
            if access.oauth_configured {
                rows.push(oauth_row(
                    "GitHub sign-in",
                    "Sign in with a code in your browser instead.",
                    ButtonStyle::Regular,
                ));
            }
            rows
        }
        BackendStatus::SignedOut if recommended => vec![oauth_row(
            "GitHub sign-in",
            "Sign in with a code in your browser.",
            ButtonStyle::Regular,
        )],
        BackendStatus::SignedOut => vec![oauth_row(
            "Not signed in",
            "Sign in to load your pull requests.",
            ButtonStyle::Primary,
        )],
        BackendStatus::Authorizing {
            user_code,
            verification_url,
        } => {
            let code = !user_code.is_empty();
            vec![
                if code {
                    form_row(
                        "Enter this code on GitHub",
                        Some("Waiting for GitHub to confirm the sign-in.".into()),
                        label(user_code.clone(), typography::DEVICE_CODE, p.foreground)
                            .font_family("Menlo")
                            .font_weight(FontWeight::SEMIBOLD),
                        p,
                    )
                } else {
                    form_row("Requesting a device code…", None, row(), p)
                },
                row()
                    .justify_end()
                    .px(px(14.))
                    .py_2()
                    .child(action(
                        "cancel-login",
                        "Cancel",
                        ButtonStyle::Regular,
                        AccountAction::CancelSignIn,
                    ))
                    .when(code, |line| {
                        line.child(action(
                            "copy-code",
                            "Copy Code",
                            ButtonStyle::Regular,
                            AccountAction::CopyCode(user_code.clone()),
                        ))
                        .child(action(
                            "open-device-page",
                            "Open GitHub",
                            ButtonStyle::Primary,
                            AccountAction::OpenVerificationPage(verification_url.clone()),
                        ))
                    }),
            ]
        }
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
                        Some(
                            if access.uses_cli() {
                                "github.com · GitHub CLI"
                            } else {
                                "github.com · GitHub sign-in"
                            }
                            .into(),
                        ),
                        row()
                            .when(access.uses_cli(), |line| {
                                line.child(action(
                                    "retry-login",
                                    "Reconnect",
                                    ButtonStyle::Regular,
                                    AccountAction::Reconnect,
                                ))
                            })
                            .child(action(
                                "sign-out",
                                if access.uses_cli() {
                                    "Disconnect"
                                } else {
                                    "Sign Out"
                                },
                                ButtonStyle::Regular,
                                AccountAction::SignOut,
                            )),
                        p,
                    )
                    .flex_1()
                    .min_w_0(),
                ),
            ]
        }
        _ => auth_panel(status, account, access, p, true, act.clone(), failure)
            .map(|section| section.p_3())
            .into_iter()
            .collect(),
    };
    let choosing = !access.uses_cli()
        && matches!(
            status,
            BackendStatus::SignedOut
                | BackendStatus::NotConfigured
                | BackendStatus::Ready(_)
                | BackendStatus::Failed(_)
        );
    if choosing {
        let signed_out = matches!(
            status,
            BackendStatus::SignedOut | BackendStatus::NotConfigured
        );
        let primary = recommended && signed_out;
        let (title, value) = match access.cli {
            Some(GitHubCliStatus::Available) => {
                ("Use GitHub CLI Account", AccountAction::UseGitHubCli)
            }
            _ => ("Check Again", AccountAction::CheckGitHubCli),
        };
        let busy = matches!(
            access.cli,
            Some(GitHubCliStatus::Checking | GitHubCliStatus::Connecting)
        );
        let cli_row = form_row(
            if primary {
                "GitHub CLI account (recommended)"
            } else {
                "GitHub CLI account"
            },
            Some(github_cli::message(access.cli).into()),
            row().when(!busy, |line| {
                line.child(action(
                    "use-github-cli",
                    title,
                    if primary {
                        ButtonStyle::Primary
                    } else {
                        ButtonStyle::Regular
                    },
                    value,
                ))
            }),
            p,
        );
        rows.insert(if primary { 0 } else { rows.len() }, cli_row);
    }
    let footer = if access.uses_cli() && matches!(status, BackendStatus::Ready(_)) {
        Some(github_cli::CONNECTED_FOOTER)
    } else if access.uses_cli() || (choosing && recommended) {
        Some(github_cli::CHOICE_FOOTER)
    } else {
        None
    };
    form_group("Account", rows, footer.map(Into::into), p)
}
