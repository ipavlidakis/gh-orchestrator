//! Only the macOS app can replace itself. Here the app says that a newer version
//! exists and opens the release page. It downloads and installs nothing.

use crate::{clock::now_ms, dispatch, platform};
use gh_backend::public_releases::ReleaseSource;
use gh_design_system::{
    ButtonStyle, Palette, button, column, form_group, form_row, label, toggle_switch, typography,
};
use gpui::{App, Global, Task, prelude::*};
use platform_composition_core::{
    frontend::Event,
    settings::SettingsChange,
    updater::{CheckError, Effect, Status, Updater},
};
use std::{sync::Arc, time::Duration};

pub struct Updates {
    pub state: Updater,
    pub build: String,
    releases: Option<Arc<dyn ReleaseSource>>,
    timer: Option<(u64, Task<()>)>,
}

impl Global for Updates {}

#[cfg(test)]
pub fn start_idle(cx: &mut App) {
    start(false, true, cx);
}

pub fn start(automatic: bool, synthetic: bool, cx: &mut App) {
    let shell = platform::shell();
    let mut updates = Updates {
        state: Updater::notice(shell.version().to_owned(), automatic, shell.release_files()),
        build: String::new(),
        releases: (!synthetic).then(|| shell.releases()).flatten(),
        timer: None,
    };
    if updates.releases.is_some() {
        updates.state.start(now());
    }
    cx.set_global(updates);
    arm_timer(cx);
}

pub fn stop(cx: &mut App) {
    cx.global_mut::<Updates>().timer = None;
}

pub fn set_automatic(enabled: bool, cx: &mut App) {
    cx.global_mut::<Updates>().state.set_automatic(enabled);
    arm_timer(cx);
}

pub fn has_update(cx: &App) -> bool {
    cx.global::<Updates>().state.offer().is_some()
}

fn check(cx: &mut App) {
    let effect = cx.global_mut::<Updates>().state.check_now(now());
    run(effect, cx);
}

fn now() -> u64 {
    u64::try_from(now_ms() / 1000).unwrap_or_default()
}

// ponytail: the delay is relative, so a computer that sleeps checks later.
fn arm_timer(cx: &mut App) {
    let updates = cx.global_mut::<Updates>();
    let deadline = updates.state.next_deadline();
    if updates.timer.as_ref().map(|(time, _)| *time) == deadline {
        return;
    }
    updates.timer = None;
    if let Some(deadline) = deadline {
        let task = cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_secs(deadline.saturating_sub(now())))
                .await;
            cx.update(|cx| {
                if let Some((_, timer)) = cx.global_mut::<Updates>().timer.take() {
                    timer.detach();
                }
                let effect = cx.global_mut::<Updates>().state.tick(now());
                run(effect, cx);
            });
        });
        cx.global_mut::<Updates>().timer = Some((deadline, task));
    }
}

/// Sends the request of a check away from the UI thread.
fn run(effect: Option<Effect>, cx: &mut App) {
    let releases = cx.global::<Updates>().releases.clone();
    if let (Some(Effect::Check { id, validator }), Some(releases)) = (effect, releases) {
        let reply = cx
            .background_executor()
            .spawn(async move { releases.latest(validator) });
        cx.spawn(async move |cx| {
            let reply = reply.await;
            cx.update(|cx| {
                cx.global_mut::<Updates>().state.checked(id, reply, now());
                arm_timer(cx);
                cx.refresh_windows();
            });
        })
        .detach();
    }
    arm_timer(cx);
    cx.refresh_windows();
}

pub fn open_settings(composition: &crate::Composition, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| settings.show_general(cx))
            .ok();
    }
    dispatch(composition, Event::OpenSettings, cx);
}

fn status_text(state: &Updater) -> String {
    match state.status() {
        Status::Checking => "Checking for updates…".into(),
        Status::Current => format!("Version {} is current", state.current()),
        Status::Available => format!(
            "Version {} is available. Download it from the release page.",
            state.offer().map_or("", |offer| offer.version.as_str())
        ),
        Status::CheckFailed(CheckError::Throttled { .. }) => {
            "GitHub temporarily limited update checks. Try again later.".into()
        }
        Status::CheckFailed(CheckError::Transport(message) | CheckError::Invalid(message)) => {
            format!("Update check failed. {message}")
        }
        Status::CheckFailed(CheckError::Http(status, _)) => {
            format!("Update check failed (HTTP {status}).")
        }
        _ => String::new(),
    }
}

pub fn settings_panel(
    updates: &Updates,
    automatic: bool,
    p: Palette,
    composition: &crate::Composition,
) -> gpui::Div {
    if updates.releases.is_none() {
        return form_group(
            "Updates",
            [form_row(
                "Updates are not available on this system yet",
                Some("New versions are on GitHub.".into()),
                gpui::div(),
                p,
            )],
            None,
            p,
        );
    }
    let state = &updates.state;
    let composition = composition.clone();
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
                move |on, cx| {
                    dispatch(
                        &composition,
                        Event::ChangeSettings(SettingsChange::AutomaticallyCheckForUpdates(on)),
                        cx,
                    );
                },
            ),
            p,
        ),
        form_row(
            format!("GHOrchestrator {}", state.current()),
            None,
            button(
                "check-for-updates",
                "Check Now",
                ButtonStyle::Regular,
                state.can_check(),
                p,
                |_, cx| check(cx),
            ),
            p,
        ),
    ];
    if let Some(offer) = state.offer() {
        let url = offer.url.clone();
        rows.push(form_row(
            format!("Version {}", offer.version),
            None,
            button(
                "update-release-page",
                "Open Release Page",
                ButtonStyle::Regular,
                true,
                p,
                move |_, _| platform::open_url(&url),
            ),
            p,
        ));
    }
    let text = status_text(state);
    column().child(
        form_group("Updates", rows, None, p).when(!text.is_empty(), |group| {
            group.child(label(text, typography::CAPTION, p.secondary).ml_0p5())
        }),
    )
}
