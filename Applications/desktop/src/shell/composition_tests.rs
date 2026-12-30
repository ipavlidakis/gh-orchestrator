//! The composition with this shell, and a test that stands in for the tray.

use super::*;
use gh_backend::{Backend, Completion, Scope, ScopeId, Ticket};
use gh_models::dashboard::Authority;
use gh_platform::{Appearance, Platform, Storage, WebUrl};
use gpui::{TestAppContext, VisualTestContext};
use platform_composition_ui::{Adapters, start_with};
use std::{cmp::Ordering, io, path::Path, sync::Arc, time::Instant};

struct NoBackend;

impl Backend for NoBackend {
    fn open(&self, _: Scope) -> Option<ScopeId> {
        None
    }
    fn submit(
        &mut self,
        _: ScopeId,
        _: Option<Authority>,
        _: serde_json::Value,
        _: Completion,
    ) -> Option<Ticket> {
        None
    }
    fn cancel(&self, _: Ticket) {}
    fn close(&self, _: ScopeId) {}
    fn shutdown(&self) {}
}

struct NoPlatform;

impl Platform for NoPlatform {
    fn open_url(&self, _: &WebUrl) {}
    fn appearance(&self) -> Appearance {
        Appearance {
            dark: false,
            solid: true,
        }
    }
    fn set_dock_visible(&self, _: bool) {}
    fn set_login_enabled(&self, _: bool) {}
    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        left.cmp(right)
    }
}

struct NoStorage;

impl Storage for NoStorage {
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn replace(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
}

thread_local! {
    /// The quits that the shell asked for. A GPUI test stays on its thread.
    static QUITS: Cell<usize> = const { Cell::new(0) };
}

/// Starts the app and returns its tray.
fn start(waits_for_tray: bool, cx: &mut TestAppContext) -> Rc<Tray> {
    let shell = Box::leak(Box::new(DesktopShell {
        waits_for_tray,
        quit: Some(|_| QUITS.set(QUITS.get() + 1)),
        ..Default::default()
    }));
    let tray = shell.tray.clone();
    // With a tray at start, as after the adapter reports its host.
    tray.set_present(waits_for_tray);
    cx.update(|cx| {
        let adapters = Adapters {
            backend: Box::new(NoBackend),
            platform: Box::new(NoPlatform),
            storage: Arc::new(NoStorage),
        };
        start_with(cx, adapters, shell, "settings.json".into(), false);
    });
    cx.run_until_parked();
    tray
}

fn click(tray: &Tray, cx: &mut TestAppContext) {
    tray.click(Instant::now());
    cx.run_until_parked();
}

/// Presses the close button of the system on the only window and returns how often
/// the shell asked to quit. The button never closes the window itself: the shell
/// hides it, or quits.
fn close_window(cx: &mut TestAppContext) -> usize {
    let window = cx.windows()[0];
    QUITS.set(0);
    assert!(!VisualTestContext::from_window(window, cx).simulate_close());
    cx.run_until_parked();
    QUITS.take()
}

/// The windows after a hide. Only Linux cannot hide one, so it removes it.
const HIDDEN: usize = if cfg!(target_os = "linux") { 0 } else { 1 };

#[gpui::test]
fn without_a_tray_the_dashboard_opens_and_its_close_quits(cx: &mut TestAppContext) {
    start(false, cx);
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(close_window(cx), 1);
}

#[gpui::test]
fn with_a_tray_clicks_toggle_and_close_puts_away(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    assert_eq!(cx.windows().len(), 0);
    click(&tray, cx);
    assert_eq!(cx.windows().len(), 1);
    click(&tray, cx);
    assert_eq!(cx.windows().len(), HIDDEN);
    if HIDDEN == 0 {
        click(&tray, cx);
    }
    assert_eq!(close_window(cx), 0);
    assert_eq!(cx.windows().len(), HIDDEN);
}

#[gpui::test]
fn a_click_opens_a_new_window_when_the_old_one_is_gone(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    click(&tray, cx);
    let old = cx.windows()[0];
    old.update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    click(&tray, cx);
    assert_eq!(cx.windows().len(), 1);
    assert_ne!(cx.windows()[0].window_id(), old.window_id());
}

/// The only window gets the focus and loses it again.
fn lose_focus(cx: &mut TestAppContext) {
    let window = cx.windows()[0];
    let mut view = VisualTestContext::from_window(window, cx);
    view.update(|window, _| window.activate_window());
    view.run_until_parked();
    view.deactivate_window();
    view.run_until_parked();
}

#[gpui::test]
fn without_a_tray_a_loss_of_focus_changes_nothing(cx: &mut TestAppContext) {
    start(false, cx);
    lose_focus(cx);
    assert_eq!(cx.windows().len(), 1);
}

#[gpui::test]
fn with_a_tray_a_loss_of_focus_puts_away_and_guards_the_next_click(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    click(&tray, cx);
    lose_focus(cx);
    assert_eq!(cx.windows().len(), HIDDEN);
    click(&tray, cx);
    assert_eq!(cx.windows().len(), HIDDEN);
}

#[gpui::test]
fn two_fast_clicks_open_one_window(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    tray.click(Instant::now());
    click(&tray, cx);
    assert_eq!(cx.windows().len(), 1);
}

#[gpui::test]
fn a_tray_that_comes_and_goes_changes_what_close_does(cx: &mut TestAppContext) {
    let tray = start(false, cx);
    tray.set_present(true);
    assert_eq!(close_window(cx), 0);
    if HIDDEN == 0 {
        click(&tray, cx);
    }
    tray.set_present(false);
    assert_eq!(close_window(cx), 1);
}

#[gpui::test]
fn a_second_launch_shows_the_dashboard_and_never_hides_it(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    for _ in 0..2 {
        tray.send(WindowEvent::ShowDashboard);
        cx.run_until_parked();
        assert_eq!(cx.windows().len(), 1);
    }
}

/// Settings stands for any other window, such as a pull request viewer.
#[gpui::test]
fn another_window_keeps_the_app_usable_when_the_dashboard_goes(cx: &mut TestAppContext) {
    let tray = start(true, cx);
    tray.send(WindowEvent::OpenSettings);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    click(&tray, cx);
    assert_eq!(cx.windows().len(), 2);
    click(&tray, cx);
    assert_eq!(cx.windows().len(), 1 + HIDDEN);
    if HIDDEN == 0 {
        click(&tray, cx);
        assert_eq!(cx.windows().len(), 2);
    }
}
