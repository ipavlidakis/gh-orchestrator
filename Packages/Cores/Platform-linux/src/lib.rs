//! The platform ports on Linux.

// Test builds also run on other Unix systems, so that a developer can run them.
#![cfg(any(target_os = "linux", all(test, unix)))]
#![forbid(unsafe_code)]

mod autostart;
mod order;
mod storage;
#[cfg(test)]
mod temporary;

pub use storage::{FileStorage, config_home};

use gh_platform::{Appearance, Platform};
use std::{
    cmp::Ordering,
    env, io,
    process::{Command, Stdio},
    thread,
};

pub struct LinuxPlatform {
    /// `None` when there is no configuration directory or executable path.
    autostart: Option<autostart::Autostart>,
    launch: Box<dyn Fn(Command)>,
}

impl LinuxPlatform {
    pub fn new() -> Self {
        let autostart = config_home()
            .zip(env::current_exe().ok())
            .map(|(config, program)| autostart::Autostart::new(&config, program));
        Self {
            autostart,
            launch: Box::new(launch),
        }
    }

    /// Whether the desktop starts this program at login, as read from disk.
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

impl Default for LinuxPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl Platform for LinuxPlatform {
    fn open_url(&self, url: &str) {
        // The shared URL rule goes in front of this call. Until then, keep the macOS rule.
        if is_web_url(url) {
            let mut command = Command::new("xdg-open");
            command.arg(url);
            (self.launch)(command);
        }
    }

    fn appearance(&self) -> Appearance {
        // There is no translucent material, so surfaces are solid.
        // ponytail: `dark` is always false. No view reads it, because GPUI reports the
        // window appearance. Read the desktop portal with zbus if a view needs it.
        Appearance {
            dark: false,
            solid: true,
        }
    }

    fn set_dock_visible(&self, _visible: bool) {}

    fn set_login_enabled(&self, enabled: bool) {
        // The port has no result. `login_enabled` reports the real state.
        let _ = self.set_login(enabled);
    }

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        order::compare_names(left, right)
    }
}

fn launch(mut command: Command) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(mut child) = command.spawn() {
        // Collect the exit status, so that no zombie process stays.
        thread::spawn(move || child.wait());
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
    fn opens_only_web_urls_with_one_fixed_argument() {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let seen = calls.clone();
        let platform = LinuxPlatform {
            autostart: None,
            launch: Box::new(move |command: Command| {
                let arguments: Vec<_> = command.get_args().map(|a| a.to_owned()).collect();
                seen.borrow_mut()
                    .push((command.get_program().to_owned(), arguments));
            }),
        };
        let accepted = [
            "https://github.com/a/b/pull/1?x=$(id)&y=;#c",
            "HTTP://localhost:8080",
            "https://[::1]:1/",
        ];
        for url in accepted {
            platform.open_url(url);
        }
        for url in [
            "",
            "github.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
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
            "https://github.com\\@evil.example",
            "https://github.com/\n",
            "--help",
        ] {
            platform.open_url(url);
        }
        let calls = calls.borrow();
        assert_eq!(calls.len(), accepted.len());
        for ((program, arguments), url) in calls.iter().zip(accepted) {
            assert_eq!(program, "xdg-open");
            assert_eq!(arguments, &[url]);
        }
    }
}
