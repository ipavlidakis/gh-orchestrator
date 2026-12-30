//! What the shell knows about the tray. The adapter of each system drives this
//! on the UI thread. All rules that both systems share are here.

use platform_composition_ui::WindowEvent;
use std::{
    cell::{Cell, OnceCell},
    time::{Duration, Instant},
};

/// A click on the icon first takes the focus, which puts the dashboard away. The
/// click that follows must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct Tray {
    present: Cell<bool>,
    hidden_by_focus: Cell<Option<Instant>>,
    events: OnceCell<Box<dyn Fn(WindowEvent)>>,
}

impl Tray {
    /// Whether a tray shows the icon of the app now.
    pub fn present(&self) -> bool {
        self.present.get()
    }

    // No adapter drives the tray yet. The next pull requests add them. The tests
    // that call this do not link on macOS.
    #[cfg_attr(any(not(test), target_os = "macos"), allow(dead_code))]
    pub fn set_present(&self, present: bool) {
        self.present.set(present);
    }

    /// The dashboard was put away because it lost the focus.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn hid_for_focus(&self, now: Instant) {
        self.hidden_by_focus.set(Some(now));
    }

    /// A click on the icon.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn click(&self, now: Instant) {
        if !self.guards(now) {
            self.send(WindowEvent::ToggleDashboard);
        }
    }

    fn guards(&self, now: Instant) -> bool {
        self.hidden_by_focus
            .get()
            .is_some_and(|at| now.duration_since(at) < REOPEN_GUARD)
    }

    pub fn connect(&self, events: Box<dyn Fn(WindowEvent)>) {
        // The composition installs the shell once.
        let _ = self.events.set(events);
    }

    pub fn send(&self, event: WindowEvent) {
        if let Some(events) = self.events.get() {
            events(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn a_click_right_after_a_hide_by_focus_loss_does_nothing() {
        let tray = Tray::default();
        let clicks = Rc::new(RefCell::new(0));
        let counted = clicks.clone();
        tray.connect(Box::new(move |_| *counted.borrow_mut() += 1));
        let start = Instant::now();

        tray.click(start);
        tray.hid_for_focus(start);
        tray.click(start + Duration::from_millis(199));
        assert_eq!(*clicks.borrow(), 1);
        tray.click(start + REOPEN_GUARD);
        assert_eq!(*clicks.borrow(), 2);
    }
}
