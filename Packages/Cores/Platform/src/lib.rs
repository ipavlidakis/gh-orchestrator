#![forbid(unsafe_code)]

//! Platform services and values shared by frontend composition and views.

mod program;
mod web_url;

pub use program::path_locations;

use std::{cmp::Ordering, io, path::Path};

pub use web_url::WebUrl;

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
    fn compare_names(&self, left: &str, right: &str) -> Ordering;
}

/// Storage for the existing settings document. A failed replacement leaves the
/// previous document available.
pub trait Storage: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
}
