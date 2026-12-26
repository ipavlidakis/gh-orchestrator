#[cfg(feature = "render-fixture")]
mod fixture;

use crate::{clock::now_ms, dispatch as dispatch_event, platform};
use gh_design_system::Palette;
use gpui::{App, Global, Task};
use platform_composition_core::updater::{Effect, Updater};
use platform_composition_core::{frontend::Event, settings::SettingsChange};
use std::cell::RefCell;
use std::time::Duration;
use updater_feature_macos as native;
use updater_feature_ui::Action;

thread_local! {
    static VERSION: RefCell<(String, String)> = const { RefCell::new((String::new(), String::new())) };
}

pub struct Updates {
    pub state: Updater,
    pub build: String,
    #[cfg(feature = "render-fixture")]
    fixture: bool,
    timer: Option<(u64, Task<()>)>,
}

impl Global for Updates {}

pub fn start(automatic: bool, _synthetic: bool, cx: &mut App) {
    native::version(version);
    let (version, build) = VERSION.take();
    cx.set_global(Updates {
        state: Updater::new(version, automatic),
        build,
        #[cfg(feature = "render-fixture")]
        fixture: _synthetic || std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY").is_some(),
        timer: None,
    });
    #[cfg(feature = "render-fixture")]
    if fixture::start(cx) {
        return;
    }
    native::start(time_changed, completed);
    cx.global_mut::<Updates>().state.start(now());
    arm_timer(cx);
}

pub fn stop(cx: &mut App) {
    cx.global_mut::<Updates>().timer = None;
    native::stop();
}

pub fn set_automatic(enabled: bool, cx: &mut App) {
    cx.global_mut::<Updates>().state.set_automatic(enabled);
    arm_timer(cx);
}

pub fn check(cx: &mut App) {
    let effect = cx.global_mut::<Updates>().state.check_now(now());
    dispatch(effect, cx);
}

pub fn download(cx: &mut App) {
    let effect = cx.global_mut::<Updates>().state.download();
    dispatch(effect, cx);
}

pub fn install(cx: &mut App) {
    let effect = cx.global_mut::<Updates>().state.install();
    dispatch(effect, cx);
}

pub fn discard(cx: &mut App) {
    let effect = cx.global_mut::<Updates>().state.discard();
    dispatch(effect, cx);
}

fn now() -> u64 {
    u64::try_from(now_ms() / 1000).unwrap_or_default()
}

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
                let updates = cx.global_mut::<Updates>();
                if updates.timer.as_ref().map(|(time, _)| *time) != Some(deadline) {
                    return;
                }
                if let Some((_, timer)) = updates.timer.take() {
                    timer.detach();
                }
                let effect = updates.state.tick(now());
                dispatch(effect, cx);
            });
        });
        cx.global_mut::<Updates>().timer = Some((deadline, task));
    }
}

fn dispatch(effect: Option<Effect>, cx: &mut App) {
    if let Some(effect) = effect {
        #[cfg(feature = "render-fixture")]
        if cx.global::<Updates>().fixture {
            fixture::apply(effect, cx);
            cx.refresh_windows();
            return;
        }
        native::request(effect);
    }
    arm_timer(cx);
    cx.refresh_windows();
}

fn time_changed(woke: bool) {
    platform::update(|cx| {
        let updates = cx.global_mut::<Updates>();
        // The deadline is wall-clock time, but the armed delay is relative.
        updates.timer = None;
        let effect = if woke {
            updates.state.wake(now())
        } else {
            None
        };
        dispatch(effect, cx);
    });
}

fn version(version: &str, build: &str) {
    VERSION.set((version.to_owned(), build.to_owned()));
}

fn completed(id: u64, reply: native::Reply) {
    platform::update(|cx| {
        let updater = &mut cx.global_mut::<Updates>().state;
        match reply {
            native::Reply::Checked(result) => updater.checked(id, *result, now()),
            native::Reply::Downloaded(result) => updater.downloaded(id, result),
            native::Reply::InstallFailed(error) => updater.install_failed(id, error),
        }
        arm_timer(cx);
        cx.refresh_windows();
    });
}

pub fn has_update(cx: &App) -> bool {
    cx.global::<Updates>().state.offer().is_some()
}

pub fn open_settings(composition: &crate::Composition, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| settings.show_general(cx))
            .ok();
    }
    dispatch_event(composition, Event::OpenSettings, cx);
}

pub fn settings_panel(
    updates: &Updates,
    automatic: bool,
    palette: Palette,
    composition: &crate::Composition,
) -> gpui::Div {
    let composition = composition.clone();
    updater_feature_ui::settings_panel(
        &updates.state,
        &updates.build,
        now(),
        palette,
        automatic,
        move |on, cx| {
            dispatch_event(
                &composition,
                Event::ChangeSettings(SettingsChange::AutomaticallyCheckForUpdates(on)),
                cx,
            );
        },
        |action, cx| match action {
            Action::Check => check(cx),
            Action::Download => download(cx),
            Action::Install => install(cx),
            Action::Discard => discard(cx),
            Action::OpenUrl(url) => platform::open_url(&url),
        },
    )
}
