//! What the shell knows about the tray. The adapter of each system reports
//! through [`TrayEvents`], and all rules that both systems share are here.

use crate::signal::Signal;
use gh_platform::TrayCommand;
use platform_composition_ui::WindowEvent;
use std::{
    cell::{Cell, OnceCell},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// What the tray of a system reports.
#[derive(Clone, Copy, Debug)]
pub enum TrayEvent {
    /// Whether a panel now shows the icon.
    Present(bool),
    /// A button went down on the icon, on a system that tells.
    Press,
    /// A click on the icon.
    Click,
    /// A choice in the menu of the icon.
    Menu(TrayCommand),
}

/// Carries the events of an adapter from its thread to the UI thread.
#[derive(Default)]
pub struct TrayEvents {
    signal: Signal,
    waiting: Mutex<Vec<TrayEvent>>,
}

impl TrayEvents {
    fn waiting(&self) -> MutexGuard<'_, Vec<TrayEvent>> {
        self.waiting
            .lock()
            .expect("nothing panics with the lock held")
    }

    pub fn push(&self, event: TrayEvent) {
        self.waiting().push(event);
        self.signal.raise();
    }

    pub(crate) async fn take(&self) -> Vec<TrayEvent> {
        self.signal.raised().await;
        std::mem::take(&mut *self.waiting())
    }
}

/// A click on the icon first takes the focus, which puts the dashboard away. The
/// click that follows must not open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct Tray {
    present: Cell<bool>,
    reported: Cell<bool>,
    hidden_by_focus: Cell<Option<Instant>>,
    pressed: Cell<Option<Instant>>,
    events: OnceCell<Box<dyn Fn(WindowEvent)>>,
}

impl Tray {
    /// Whether a tray shows the icon of the app now.
    pub fn present(&self) -> bool {
        self.present.get()
    }

    pub fn set_present(&self, present: bool) {
        self.present.set(present);
    }

    /// Takes one event of the adapter. `background` says that the app started to
    /// wait for a tray; else the dashboard opens when the first report finds none.
    pub fn take(&self, event: TrayEvent, background: bool, now: Instant) {
        match event {
            TrayEvent::Present(present) => {
                self.set_present(present);
                if !self.reported.replace(true) && !present && !background {
                    self.send(WindowEvent::ShowDashboard);
                }
            }
            TrayEvent::Press => self.pressed.set(Some(now)),
            // The focus goes when the button goes down, however long the press is.
            TrayEvent::Click => self.click(self.pressed.take().unwrap_or(now)),
            // No focus guard: a choice in the menu means what it says.
            TrayEvent::Menu(command) => self.send(match command {
                TrayCommand::Open => WindowEvent::ShowDashboard,
                TrayCommand::Settings => WindowEvent::OpenSettings,
                TrayCommand::Quit => WindowEvent::Quit,
            }),
        }
    }

    /// The dashboard was put away because it lost the focus.
    pub fn hid_for_focus(&self, now: Instant) {
        self.hidden_by_focus.set(Some(now));
    }

    pub(crate) fn click(&self, now: Instant) {
        if self.guards(now) {
            eprintln!("ignored a click right after a focus loss");
        } else {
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

    #[test]
    fn a_long_press_that_took_the_focus_does_not_open_the_dashboard_again() {
        let tray = Tray::default();
        let clicks = Rc::new(RefCell::new(0));
        let counted = clicks.clone();
        tray.connect(Box::new(move |_| *counted.borrow_mut() += 1));
        let start = Instant::now();

        // The press can arrive before or after the focus loss.
        for (press, loss) in [(0, 5), (5, 0)] {
            tray.take(TrayEvent::Press, true, start + Duration::from_millis(press));
            tray.hid_for_focus(start + Duration::from_millis(loss));
            tray.take(TrayEvent::Click, true, start + Duration::from_secs(1));
        }
        assert_eq!(*clicks.borrow(), 0);
        tray.take(TrayEvent::Click, true, start + Duration::from_secs(2));
        assert_eq!(*clicks.borrow(), 1);
    }

    #[test]
    fn only_a_start_without_tray_and_without_background_shows_the_dashboard() {
        for (first, background, shows) in [
            (false, false, 1),
            (false, true, 0),
            (true, false, 0),
            (true, true, 0),
        ] {
            let tray = Tray::default();
            let sent = Rc::new(RefCell::new(0));
            let counted = sent.clone();
            tray.connect(Box::new(move |_| *counted.borrow_mut() += 1));
            tray.take(TrayEvent::Present(first), background, Instant::now());
            // A tray that goes away later opens nothing.
            tray.take(TrayEvent::Present(false), background, Instant::now());
            assert_eq!(*sent.borrow(), shows, "{first} {background}");
        }
    }

    #[test]
    fn each_menu_entry_asks_for_its_action_also_right_after_a_focus_loss() {
        let tray = Tray::default();
        let sent = Rc::new(RefCell::new(Vec::new()));
        let seen = sent.clone();
        tray.connect(Box::new(move |event| seen.borrow_mut().push(event)));
        let start = Instant::now();
        tray.hid_for_focus(start);
        for command in TrayCommand::MENU {
            tray.take(TrayEvent::Menu(command), true, start);
        }
        assert!(matches!(
            sent.borrow()[..],
            [
                WindowEvent::ShowDashboard,
                WindowEvent::OpenSettings,
                WindowEvent::Quit
            ]
        ));
    }
}
