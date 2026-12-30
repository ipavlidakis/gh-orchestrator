//! The platform ports on Windows. `native` has all of the unsafe code.

#![cfg(windows)]

mod autostart;
mod native;
mod storage;

pub use storage::{FileStorage, config_home};

use gh_platform::{Appearance, Platform};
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
    fn open_url(&self, url: &str) {
        // The shared URL rule goes in front of this call. Until then, keep the macOS rule.
        if is_web_url(url) {
            (self.launch)(url);
        }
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

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        native::compare_names(left, right)
    }
}

/// `http` or `https`, with a host and without user information.
fn is_web_url(url: &str) -> bool {
    // RFC 3986 characters only, so that a quote or a space cannot split a command line.
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b);
    if !url.bytes().all(allowed) {
        return false;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match authority.strip_prefix('[') {
        Some(address) => match address.split_once(']') {
            Some(parts) => parts,
            None => return false,
        },
        None => authority.split_at(authority.find(':').unwrap_or(authority.len())),
    };
    (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        && !authority.contains('@')
        && !host.is_empty()
        && (port.is_empty()
            || port
                .strip_prefix(':')
                .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_digit())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn opens_only_web_urls() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let seen = calls.clone();
        let platform = WindowsPlatform {
            autostart: None,
            launch: Box::new(move |url| seen.borrow_mut().push(url.to_owned())),
        };
        let accepted = [
            "https://github.com/a/b/pull/1?x=1&y=%20#c",
            "HTTP://localhost:8080",
            "https://[::1]:1/",
        ];
        for url in accepted {
            platform.open_url(url);
        }
        for url in [
            "",
            "github.com",
            r"C:\Windows\System32\calc.exe",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:",
            "https://",
            "https:///path",
            "https://:443/",
            "https://user@github.com",
            "https://user:secret@github.com",
            "https://github.com:abc",
            "https://[::1",
            "https://git hub.com",
            "https://github.com/a b",
            "https://github.com/\" --new-window",
            "https://github.com/?q=\"",
            "https://github.com/é",
            r"https://github.com\@evil.example",
            "https://github.com/\0",
        ] {
            platform.open_url(url);
        }
        assert_eq!(*calls.borrow(), accepted);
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
