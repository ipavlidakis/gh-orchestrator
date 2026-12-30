//! Start at login, as a value of the current user's `Run` key.

use crate::native;
use std::{io, path::PathBuf};

const VALUE: &str = "GHOrchestrator";
/// Windows ignores a longer `Run` command.
const COMMAND_LIMIT: usize = 260;
/// At login the app shows its icon only.
const BACKGROUND: &str = " --background";

pub struct Autostart {
    run: String,
    /// Task Manager records here that the user turned an entry off.
    approved: String,
    program: PathBuf,
}

impl Autostart {
    pub fn current_user(program: PathBuf) -> Self {
        const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion";
        Self {
            run: format!(r"{ROOT}\Run"),
            approved: format!(r"{ROOT}\Explorer\StartupApproved\Run"),
            program,
        }
    }

    pub fn set(&self, enabled: bool) -> io::Result<()> {
        if !enabled {
            return native::delete_value(&self.run, VALUE);
        }
        native::set_string(&self.run, VALUE, &self.command()?)?;
        // The user asked for it now, so an older Task Manager choice must not win.
        native::delete_value(&self.approved, VALUE)
    }

    /// Gives the entry of an older version, the path alone, the argument of today.
    pub fn upgrade(&self) -> io::Result<()> {
        let command = self.command()?;
        let old = command.strip_suffix(BACKGROUND);
        if native::string(&self.run, VALUE)?.as_deref() != old {
            return Ok(());
        }
        // Not `set`: what the user chose in Task Manager stays.
        native::set_string(&self.run, VALUE, &command)
    }

    /// True only when the value starts this program and Task Manager has not turned it off.
    pub fn enabled(&self) -> io::Result<bool> {
        // An older version wrote the path alone.
        let command = self.command()?;
        let value = native::string(&self.run, VALUE)?;
        if value.is_none_or(|value| value != command && format!("{value}{BACKGROUND}") != command) {
            return Ok(false);
        }
        // An odd first byte means off.
        let state = native::first_byte(&self.approved, VALUE)?;
        Ok(state.is_none_or(|byte| byte & 1 == 0))
    }

    /// The quoted program path and the argument. A Windows path cannot contain a quote.
    fn command(&self) -> io::Result<String> {
        let command = self
            .program
            .to_str()
            .filter(|path| !path.contains(['"', '\0']))
            .map(|path| format!("\"{path}\"{BACKGROUND}"))
            .filter(|command| command.encode_utf16().count() <= COMMAND_LIMIT);
        command.ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    /// A registry key of this test only, removed when dropped.
    struct Key(String);

    impl Drop for Key {
        fn drop(&mut self) {
            let _ = native::delete_tree(&self.0);
        }
    }

    #[test]
    fn is_off_until_enabled_and_reports_the_registry() {
        let key = Key(format!(r"Software\GHOrchestratorTest-{}", process::id()));
        let autostart = |program: &str| Autostart {
            run: format!(r"{}\Run", key.0),
            approved: format!(r"{}\Approved", key.0),
            program: program.into(),
        };
        let this = autostart(r"C:\Program Files\GH Orchestrator\gho.exe");
        assert!(!this.enabled().unwrap());
        this.set(false).unwrap();
        this.set(true).unwrap();
        assert!(this.enabled().unwrap());
        assert_eq!(
            native::string(&this.run, VALUE).unwrap().as_deref(),
            Some(r#""C:\Program Files\GH Orchestrator\gho.exe" --background"#)
        );
        // The entry of an older version still counts.
        native::set_string(
            &this.run,
            VALUE,
            r#""C:\Program Files\GH Orchestrator\gho.exe""#,
        )
        .unwrap();
        assert!(this.enabled().unwrap());
        this.upgrade().unwrap();
        assert_eq!(
            native::string(&this.run, VALUE).unwrap().as_deref(),
            Some(r#""C:\Program Files\GH Orchestrator\gho.exe" --background"#)
        );
        assert!(!autostart(r"C:\elsewhere\gho.exe").enabled().unwrap());

        native::set_binary(&this.approved, VALUE, &[3, 0, 0, 0]).unwrap();
        assert!(!this.enabled().unwrap());
        this.set(true).unwrap();
        assert!(this.enabled().unwrap());

        this.set(false).unwrap();
        assert!(!this.enabled().unwrap());
    }

    #[test]
    fn refuses_a_path_that_windows_would_not_start() {
        let long = format!(r"C:\{}.exe", "a".repeat(COMMAND_LIMIT));
        for program in [long.as_str(), "C:\\a\"b.exe"] {
            assert!(Autostart::current_user(program.into()).command().is_err());
        }
    }
}
