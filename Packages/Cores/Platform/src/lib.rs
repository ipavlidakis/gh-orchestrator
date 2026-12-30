#![forbid(unsafe_code)]

//! Platform services and values shared by frontend composition and views.

mod program;
mod web_url;

mod order;
pub use order::compare_repository_names;
pub use program::path_locations;

use std::{cmp::Ordering, io, path::Path};

pub use web_url::WebUrl;

/// An entry of the menu of the tray icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Open,
    Settings,
    Quit,
}

impl TrayCommand {
    /// The menu, from top to bottom.
    pub const MENU: [Self; 3] = [Self::Open, Self::Settings, Self::Quit];

    /// The words of the More menu of the dashboard.
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open GHOrchestrator",
            Self::Settings => "Settings…",
            Self::Quit => "Quit GHOrchestrator",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Appearance {
    pub dark: bool,
    pub solid: bool,
}

/// Desktop services used on the UI thread.
pub trait Platform {
    fn open_url(&self, url: &WebUrl);
    fn appearance(&self) -> Appearance;
    fn set_dock_visible(&self, visible: bool);
    fn set_login_enabled(&self, enabled: bool);
    /// Whether the system starts the app at login, as read back from it. `None`
    /// where the app does not read it.
    fn login_state(&self) -> Option<io::Result<bool>> {
        None
    }
    fn compare_names(&self, left: &str, right: &str) -> Ordering;
}

/// Storage for the existing settings document. A failed replacement leaves the
/// previous document available.
pub trait Storage: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
}

/// Why this system shows no notification of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationObstacle {
    /// The person turned the notifications of the app off.
    Off,
    /// No notification service answers.
    NoService,
}
