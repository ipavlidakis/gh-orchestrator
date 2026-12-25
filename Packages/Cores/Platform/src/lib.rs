#![forbid(unsafe_code)]

//! Platform services and values shared by frontend composition and views.

use std::{cmp::Ordering, io, path::Path};

#[derive(Clone, Copy)]
pub struct Appearance {
    pub dark: bool,
    pub solid: bool,
}

pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Desktop services used on the UI thread.
pub trait Platform {
    fn open_url(&self, url: &str);
    fn copy(&self, text: &str);
    fn appearance(&self) -> Appearance;
    fn set_dock_visible(&self, visible: bool);
    fn set_login_enabled(&self, enabled: bool);
    fn icon(&self, name: &str, color: u32) -> Option<Icon>;
    fn compare_names(&self, left: &str, right: &str) -> Ordering;
}

/// Storage for the existing settings document. A failed replacement leaves the
/// previous document available.
pub trait Storage: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
}
