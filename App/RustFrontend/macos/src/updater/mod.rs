mod panel;
pub use panel::{has_update, open_settings, settings_panel};
#[cfg(feature = "render-fixture")]
mod fixture;
mod wire;

use crate::{clock::now_ms, platform};
use gh_rust_frontend::updater::{Effect, Updater};
use gpui::{App, Global, Task};
use std::cell::RefCell;
use std::time::Duration;

type Completion = extern "C" fn(u64, i32, *const u8, usize);

unsafe extern "C" {
    fn gh_macos_updater_start(wake: extern "C" fn());
    fn gh_macos_updater_stop();
    fn gh_macos_updater_version(complete: Completion);
    fn gh_macos_updater_request(
        kind: i32,
        id: u64,
        bytes: *const u8,
        count: usize,
        complete: Completion,
    );
}

thread_local! {
    static VERSION: RefCell<(String, String)> = const { RefCell::new((String::new(), String::new())) };
}

pub struct Updates {
    pub state: Updater,
    pub build: String,
    timer: Option<(u64, Task<()>)>,
}

impl Global for Updates {}

pub fn start(automatic: bool, cx: &mut App) {
    unsafe { gh_macos_updater_version(version) };
    let (version, build) = VERSION.take();
    cx.set_global(Updates {
        state: Updater::new(version, automatic),
        build,
        timer: None,
    });
    #[cfg(feature = "render-fixture")]
    if fixture::start(cx) {
        return;
    }
    unsafe { gh_macos_updater_start(wake) };
    cx.global_mut::<Updates>().state.start(now());
    arm_timer(cx);
}

pub fn stop(cx: &mut App) {
    cx.global_mut::<Updates>().timer = None;
    unsafe { gh_macos_updater_stop() };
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
        if super::Shell::synthetic_fixture(cx) {
            fixture::apply(effect, cx);
            cx.refresh_windows();
            return;
        }
        let (kind, id, bytes) = wire::request(effect);
        unsafe { gh_macos_updater_request(kind, id, bytes.as_ptr(), bytes.len(), completed) };
    }
    arm_timer(cx);
    cx.refresh_windows();
}

extern "C" fn wake() {
    platform::update(|cx| {
        let effect = cx.global_mut::<Updates>().state.wake(now());
        dispatch(effect, cx);
    });
}

extern "C" fn version(_: u64, _: i32, bytes: *const u8, count: usize) {
    let text = unsafe { input(bytes, count) };
    if let Ok(text) = std::str::from_utf8(text)
        && let Some((version, build)) = text.split_once('\n')
    {
        VERSION.set((version.to_owned(), build.to_owned()));
    }
}

extern "C" fn completed(id: u64, code: i32, bytes: *const u8, count: usize) {
    let bytes = unsafe { input(bytes, count) };
    platform::update(|cx| {
        let updater = &mut cx.global_mut::<Updates>().state;
        let error = || String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
        match code {
            1 => updater.checked(id, wire::response(bytes), now()),
            -1 => updater.checked(id, Err(error()), now()),
            2 => updater.downloaded(id, Ok(())),
            -2 => updater.downloaded(id, Err(error())),
            -3 => updater.install_failed(id, error()),
            _ => return,
        }
        arm_timer(cx);
        cx.refresh_windows();
    });
}

unsafe fn input<'a>(bytes: *const u8, count: usize) -> &'a [u8] {
    if bytes.is_null() || count == 0 || count > gh_rust_frontend::updater::METADATA_LIMIT + 32_768 {
        return &[];
    }
    // Swift keeps the owned buffer alive for the synchronous callback.
    unsafe { std::slice::from_raw_parts(bytes, count) }
}
