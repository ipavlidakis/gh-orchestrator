#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

use gh_design_system::{
    ButtonStyle, Palette, button, button_with_accessible_name, column, form_group, form_row, label,
    row, toggle_switch, typography,
};
use gpui::{App, Div, prelude::*};
use updater_feature_core::{CheckError, Status, Updater};

const COOLDOWN_MESSAGE: &str = "GitHub temporarily limited update checks. Check Now will become available when the cooldown ends.";

#[derive(Clone)]
pub enum Action {
    Check,
    Download,
    Discard,
    Install,
    OpenUrl(String),
}

pub fn settings_panel(
    state: &Updater,
    build: &str,
    now: u64,
    p: Palette,
    automatic: bool,
    set_automatic: impl Fn(bool, &mut App) + Clone + 'static,
    action: impl Fn(Action, &mut App) + Clone + 'static,
) -> Div {
    let status = state.status();
    let waiting = state.check_retry_at(now).is_some();
    let version = state.current();
    let offered_version = state.offer().map_or("", |offer| offer.version.as_str());
    let text = match status {
        Status::Idle => String::new(),
        Status::Checking => "Checking for updates…".into(),
        Status::Current => format!("Version {version} is current"),
        Status::Available => format!("Version {offered_version} is available"),
        Status::Downloading => format!("Downloading and verifying version {offered_version}…"),
        Status::ReadyToInstall => {
            format!("Version {offered_version} is verified and ready to install")
        }
        Status::Installing => format!("Installing version {offered_version}…"),
        Status::CheckFailed(error) => check_failure(error, now),
        Status::DownloadFailed(error) | Status::InstallFailed(error) => error.clone(),
    };
    let failed = matches!(
        status,
        Status::CheckFailed(_) | Status::DownloadFailed(_) | Status::InstallFailed(_)
    );
    let feedback = if failed { p.warning } else { p.secondary };
    let title = format!("GHOrchestrator {version} ({build})");
    let time = state.last_checked().map(|time| {
        let age = now.saturating_sub(time);
        let relative = match age {
            0..=59 => "just now".to_owned(),
            60..=3599 => format!("{} min ago", age / 60),
            3600..=86399 => format!("{} h ago", age / 3600),
            _ => format!("{} d ago", age / 86400),
        };
        format!("Last checked {relative}")
    });

    let command = |id, title, value: Action| {
        let action = action.clone();
        button(id, title, ButtonStyle::Regular, true, p, move |_, cx| {
            action(value.clone(), cx)
        })
    };
    let mut rows = vec![
        form_row(
            "Automatically check for updates",
            None,
            toggle_switch(
                "updates",
                "Automatically check for updates",
                automatic,
                true,
                p,
                set_automatic,
            ),
            p,
        ),
        form_row(
            title,
            time.map(Into::into),
            row().when(state.can_check(), |line| {
                let action = action.clone();
                line.child(button_with_accessible_name(
                    "check-for-updates",
                    if waiting { "Waiting" } else { "Check Now" },
                    if waiting {
                        "Check for updates unavailable during GitHub cooldown"
                    } else {
                        "Check for updates"
                    },
                    ButtonStyle::Regular,
                    !waiting,
                    p,
                    move |_, cx| action(Action::Check, cx),
                ))
            }),
            p,
        ),
    ];
    if let Some(offer) = state.offer() {
        let notes = offer
            .notes
            .as_ref()
            .map(|text| text.chars().take(360).collect::<String>());
        rows.push(
            column()
                .px_3()
                .py_2()
                .gap_2()
                .children(notes.map(|notes| label(notes, typography::BODY, p.foreground)))
                .child(
                    row()
                        .justify_end()
                        .flex_wrap()
                        .child(command("update-release-notes", "Release Notes", Action::OpenUrl(offer.url.clone())))
                        .when(matches!(status, Status::Available | Status::DownloadFailed(_) | Status::InstallFailed(_)), |line| {
                            line.child(command("download-update", "Download Update", Action::Download))
                        })
                        .when(*status == Status::ReadyToInstall, |line| {
                            line.child(command("discard-update", "Discard Download", Action::Discard))
                                .child(command("install-update", "Install Update", Action::Install))
                        })
                        .when(matches!(status, Status::InstallFailed(_)), |line| {
                            line.child(command("update-recovery", "Manual Recovery", Action::OpenUrl(
                                "https://github.com/ipavlidakis/gh-orchestrator/blob/main/Applications/macOS/GHOrchestrator/UpdateRecovery.md".into(),
                            )))
                        }),
                ),
        );
    }
    if waiting
        && !matches!(
            status,
            Status::Checking | Status::CheckFailed(CheckError::Throttled { .. })
        )
    {
        rows.push(label(COOLDOWN_MESSAGE, typography::CAPTION, p.warning));
    }
    form_group("Software Update", rows, None, p).when(!text.is_empty(), |group| {
        group.child(label(text, typography::CAPTION, feedback).ml_0p5())
    })
}

fn check_failure(error: &CheckError, now: u64) -> String {
    match error {
        CheckError::Transport(message) | CheckError::Invalid(message) => {
            format!("Update check failed. {message}")
        }
        CheckError::Http(status, message) => {
            format!("Update check failed (HTTP {status}). {message}")
        }
        CheckError::Throttled { retry_at } => {
            if *retry_at <= now {
                "GitHub temporarily limited update checks. Check again.".into()
            } else {
                COOLDOWN_MESSAGE.into()
            }
        }
    }
}
