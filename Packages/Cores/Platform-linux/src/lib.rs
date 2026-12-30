//! The platform ports on Linux.

// Test builds also run on other Unix systems, so that a developer can run them.
#![cfg(any(target_os = "linux", all(test, unix)))]
#![forbid(unsafe_code)]

mod autostart;
#[cfg(target_os = "linux")]
mod instance;
#[cfg(target_os = "linux")]
mod notifications;
mod storage;
#[cfg(test)]
mod temporary;
#[cfg(target_os = "linux")]
mod tray;

#[cfg(target_os = "linux")]
pub use instance::{Instance, claim_instance};
#[cfg(target_os = "linux")]
pub use notifications::{notification_obstacle, notifications_read_markup};
pub use storage::{FileStorage, config_home};
#[cfg(target_os = "linux")]
pub use tray::TrayEvent;

use gh_platform::{Appearance, Platform, WebUrl};
use std::{
    cmp::Ordering,
    env, io,
    os::unix::fs::PermissionsExt,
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
            .zip(env::current_exe().ok().map(autostart::launcher))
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
    fn open_url(&self, url: &WebUrl) {
        let mut command = Command::new("xdg-open");
        command.arg(url.argument());
        (self.launch)(command);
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

    fn login_state(&self) -> Option<io::Result<bool>> {
        Some(self.login_enabled())
    }

    fn compare_names(&self, left: &str, right: &str) -> Ordering {
        gh_platform::compare_repository_names(left, right)
    }
}

/// The program in the first absolute `PATH` entry that has it. The search of
/// the standard library also takes relative entries.
fn resolve(command: &Command) -> Option<Command> {
    let path = env::var_os("PATH")?;
    let name = command.get_program().to_str()?;
    let program = gh_platform::path_locations(&path, name)
        .into_iter()
        .find(|program| {
            program.metadata().is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        })?;
    let mut resolved = Command::new(program);
    resolved.args(command.get_args());
    Some(resolved)
}

fn launch(command: Command) {
    let Some(mut command) = resolve(&command) else {
        return;
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(mut child) = command.spawn() {
        // Collect the exit status, so that no zombie process stays.
        thread::spawn(move || child.wait());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn opens_an_address_as_one_argument() {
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
        let url = WebUrl::parse("https://github.com/a/b/pull/1?x=$(id)&y=;#c").unwrap();
        platform.open_url(&url);
        let calls = calls.borrow();
        let [(program, arguments)] = calls.as_slice() else {
            panic!("one launch");
        };
        assert_eq!(program, "xdg-open");
        assert_eq!(arguments, &[url.argument()]);
    }
}
