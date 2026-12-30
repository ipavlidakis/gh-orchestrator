//! For the app check on Windows, where `PATH` cannot replace `ShellExecuteW`:
//! the fixture build prints the address and opens no browser.

use crate::System;
use gh_platform::{Appearance, Platform, WebUrl};
use std::cmp::Ordering;

struct Recorded(Box<dyn Platform>);

pub fn record(system: System) -> System {
    System {
        platform: Box::new(Recorded(system.platform)),
        ..system
    }
}

impl Platform for Recorded {
    fn open_url(&self, url: &WebUrl) {
        eprintln!("opened {}", url.argument());
    }

    fn appearance(&self) -> Appearance {
        self.0.appearance()
    }

    fn set_dock_visible(&self, visible: bool) {
        self.0.set_dock_visible(visible);
    }

    fn set_login_enabled(&self, enabled: bool) {
        self.0.set_login_enabled(enabled);
    }

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        self.0.compare_names(left, right)
    }
}
