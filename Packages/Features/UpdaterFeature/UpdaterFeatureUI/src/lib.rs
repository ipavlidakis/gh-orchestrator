#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

use gh_design_system::{Palette, column, control, group, label, row, setting_row, typography};
use gpui::{App, Div, prelude::*, px};
use updater_feature_core::{CheckError, Status, Updater};

#[derive(Clone)]
pub enum Action {
    Check,
    Download,
    Discard,
    Install,
    OpenUrl(String),
}

fn bind(
    action: impl Fn(Action, &mut App) + Clone + 'static,
    value: Action,
) -> impl Fn(&mut App) + Clone + 'static {
    move |cx| action(value.clone(), cx)
}

pub fn settings_panel(
    state: &Updater,
    build: &str,
    now: u64,
    p: Palette,
    action: impl Fn(Action, &mut App) + Clone + 'static,
) -> Div {
    let status = state.status();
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
    let title = format!("Version {version} ({build})");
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

    group("Software Update", p)
        .child(setting_row(&title, time.as_deref().unwrap_or_default(), p).when(state.can_check(), |line| {
            line.child(control("check-for-updates", "Check Now", p, bind(action.clone(), Action::Check)).aria_label("Check for updates"))
        }))
        .when(!text.is_empty(), |group| group.child(label(text, typography::BODY, feedback).px(px(14.))))
        .when_some(state.offer(), |group, offer| {
            let url = offer.url.clone();
            let notes = offer.notes.as_ref().map(|text| text.chars().take(360).collect::<String>());
            group.child(
                column()
                    .gap_2()
                    .px(px(14.))
                    .pb_2()
                    .when_some(notes, |panel, notes| panel.child(label(notes, typography::BODY, p.foreground)))
                    .child(
                        row()
                            .child(control("update-release-notes", "Release Notes", p, bind(action.clone(), Action::OpenUrl(url))))
                            .when(matches!(status, Status::Available | Status::DownloadFailed(_) | Status::InstallFailed(_)), |line| {
                                line.child(control("download-update", "Download Update", p, bind(action.clone(), Action::Download)))
                            })
                            .when(*status == Status::ReadyToInstall, |line| {
                                line.child(control("discard-update", "Discard Download", p, bind(action.clone(), Action::Discard)))
                                    .child(control("install-update", "Install Update", p, bind(action.clone(), Action::Install)))
                            })
                            .when(matches!(status, Status::InstallFailed(_)), |line| {
                                line.child(control("update-recovery", "Manual Recovery", p, bind(action.clone(), Action::OpenUrl(
                                    "https://github.com/ipavlidakis/gh-orchestrator/blob/main/Applications/macOS/GHOrchestrator/UpdateRecovery.md".into()
                                ))))
                            }),
                    ),
            )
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
            let minutes = retry_at.saturating_sub(now).div_ceil(60);
            if minutes == 0 {
                "GitHub temporarily limited update checks. Check again.".into()
            } else {
                format!("GitHub temporarily limited update checks. Try again in {minutes} min.")
            }
        }
    }
}
