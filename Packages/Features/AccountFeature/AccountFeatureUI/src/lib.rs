#![forbid(unsafe_code)]

use account_feature_core::{AccountAction, BackendStatus};
use gh_design_system::{Palette, column, control, label, row};
use gh_models::dashboard::BackendFailure;
use gpui::{App, Div, FontWeight, prelude::*};

pub fn auth_panel(
    status: &BackendStatus,
    account: Option<&str>,
    p: Palette,
    settings: bool,
    act: impl Fn(AccountAction, &mut App) + Clone + 'static,
    failure: fn(&BackendFailure) -> String,
) -> Option<Div> {
    let section = column();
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
            )),
        BackendStatus::SignedOut => section
            .child(label(
                "Sign in to GitHub to see your pull requests.",
                12.5,
                p.secondary,
            ))
            .child(
                row().child(control("sign-in", "Sign in with GitHub", p, move |cx| {
                    act(AccountAction::SignIn, cx)
                })),
            ),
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
                    .child(control("sign-in", "Sign in with GitHub", p, move |cx| {
                        act(AccountAction::SignIn, cx)
                    })),
            )
        }
    })
}
