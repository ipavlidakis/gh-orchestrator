//! The platform ports on Windows. `native`, `instance` and `tray`
//! have all of the unsafe code.

#![cfg(windows)]

mod autostart;
mod instance;
mod native;
mod notifications;
mod storage;
mod tray;

pub use instance::claim_instance;
pub use native::show_start_failure;
pub use notifications::{notification_obstacle, open_notification_settings};
pub use storage::{FileStorage, config_home};
pub use tray::{TrayEvent, hide_dashboard, remove_icon, show_dashboard, show_icon};

use gh_platform::{Appearance, Platform, WebUrl};
use std::{cmp::Ordering, env, io};

pub struct WindowsPlatform {
    /// `None` when there is no executable path.
    autostart: Option<autostart::Autostart>,
    launch: Box<dyn Fn(&str)>,
}

impl WindowsPlatform {
    pub fn new() -> Self {
        Self {
            autostart: env::current_exe()
                .ok()
                .map(autostart::Autostart::current_user),
            launch: Box::new(native::open),
        }
    }

    /// Whether Windows starts this program at login, as read from the registry.
    pub fn login_enabled(&self) -> io::Result<bool> {
        self.autostart()?.enabled()
    }

    /// The same change as `set_login_enabled`, with its result.
    pub fn set_login(&self, enabled: bool) -> io::Result<()> {
        self.autostart()?.set(enabled)
    }

    /// Brings an entry of an older version up to date. Call it once at start.
    pub fn upgrade_login_entry(&self) {
        if let Some(autostart) = &self.autostart
            && let Err(error) = autostart.upgrade()
        {
            eprintln!("the login entry stays as it was: {error}");
        }
    }

    fn autostart(&self) -> io::Result<&autostart::Autostart> {
        self.autostart
            .as_ref()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

impl Default for WindowsPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for WindowsPlatform {
    fn open_url(&self, url: &WebUrl) {
        (self.launch)(url.argument());
    }

    fn appearance(&self) -> Appearance {
        // There is no translucent material, so surfaces are solid.
        Appearance {
            dark: native::apps_use_dark_theme(),
            solid: true,
        }
    }

    fn set_dock_visible(&self, _visible: bool) {}

    fn set_login_enabled(&self, enabled: bool) {
        // The port has no result. `login_enabled` reports the real state.
        let _ = self.set_login(enabled);
    }

    fn login_state(&self) -> Option<io::Result<bool>> {
        Some(self.login_enabled())
    }

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        gh_platform::compare_repository_names(left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn opens_the_form_for_a_browser() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let seen = calls.clone();
        let platform = WindowsPlatform {
            autostart: None,
            launch: Box::new(move |url| seen.borrow_mut().push(url.to_owned())),
        };
        platform.open_url(&WebUrl::parse("https://github.com/\" --new-window").unwrap());
        assert_eq!(*calls.borrow(), ["https://github.com/%22%20--new-window"]);
    }

    #[test]
    fn sorts_like_names() {
        let platform = WindowsPlatform::new();
        let mut names = ["b", "repo10", "repo2", "a", "Repo1", "repo"];
        names.sort_by(|a, b| platform.compare_names(a, b));
        assert_eq!(names, ["a", "b", "repo", "Repo1", "repo2", "repo10"]);
        assert_ne!(platform.compare_names("A", "a"), Ordering::Equal);
    }
}
