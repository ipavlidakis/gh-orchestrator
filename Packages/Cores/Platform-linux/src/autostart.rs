//! Start at login, as an XDG autostart entry.

use crate::FileStorage;
use gh_platform::Storage;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub struct Autostart {
    entry: PathBuf,
    program: PathBuf,
}

impl Autostart {
    pub fn new(config_home: &Path, program: PathBuf) -> Self {
        Self {
            entry: config_home.join("autostart/GHOrchestrator.desktop"),
            program,
        }
    }

    pub fn set(&self, enabled: bool) -> io::Result<()> {
        if enabled {
            let entry = format!(
                "[Desktop Entry]\nType=Application\nName=GHOrchestrator\nExec={}\nTerminal=false\n",
                self.command()?
            );
            return FileStorage.replace(&self.entry, entry.as_bytes());
        }
        match fs::remove_file(&self.entry) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// True only for an entry that starts this program and that the desktop has not turned off.
    pub fn enabled(&self) -> io::Result<bool> {
        let entry = match fs::read_to_string(&self.entry) {
            Ok(entry) => entry,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        let exec = self.command()?;
        let (mut group, mut starts, mut off) = (false, false, false);
        for line in entry.lines().map(str::trim) {
            if line.starts_with('[') {
                group = line == "[Desktop Entry]";
            } else if let Some((key, value)) = line.split_once('=').filter(|_| group) {
                match (key.trim_end(), value.trim_start()) {
                    ("Exec", value) => starts = value == exec,
                    ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false") => off = true,
                    _ => {}
                }
            }
        }
        Ok(starts && !off)
    }

    /// The `Exec` value. A start at login opens no window: it waits for the tray.
    fn command(&self) -> io::Result<String> {
        Ok(format!("{} --background", self.exec()?))
    }

    /// The program path as a quoted `Exec` argument.
    fn exec(&self) -> io::Result<String> {
        let path = self
            .program
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut quoted = String::from("\"");
        for c in path.chars() {
            match c {
                // Two layers of escapes: the quoted argument, then the string value.
                '\\' => quoted.push_str(r"\\\\"),
                '"' | '`' | '$' => {
                    quoted.push_str(r"\\");
                    quoted.push(c);
                }
                '%' => quoted.push_str("%%"),
                _ => quoted.push(c),
            }
        }
        quoted.push('"');
        Ok(quoted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temporary::Directory;

    #[test]
    fn is_off_until_enabled_and_reports_the_entry() {
        let directory = Directory::new();
        let autostart = Autostart::new(&directory.0, "/opt/GH Orchestrator/gho".into());
        assert!(!autostart.enabled().unwrap());
        autostart.set(false).unwrap();
        autostart.set(true).unwrap();
        assert!(autostart.enabled().unwrap());

        let entry = fs::read_to_string(&autostart.entry).unwrap();
        assert!(entry.contains("\nExec=\"/opt/GH Orchestrator/gho\" --background\n"));
        for turned_off in ["Hidden=true\n", "X-GNOME-Autostart-enabled=false\n"] {
            fs::write(&autostart.entry, format!("{entry}{turned_off}")).unwrap();
            assert!(!autostart.enabled().unwrap());
        }
        let moved = Autostart::new(&directory.0, "/elsewhere/gho".into());
        fs::write(&autostart.entry, &entry).unwrap();
        assert!(!moved.enabled().unwrap());

        autostart.set(false).unwrap();
        assert!(!autostart.entry.exists());
    }

    #[test]
    fn quotes_reserved_characters() {
        let exec = |path: &str| Autostart::new(Path::new("/c"), path.into()).exec();
        assert_eq!(
            exec("/a b/$x`y\"z\\w%f").unwrap(),
            r#""/a b/\\$x\\`y\\"z\\\\w%%f""#
        );
        assert!(exec("/a\nExec=evil").is_err());
    }
}
