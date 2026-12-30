use gh_platform::Storage;
use std::{
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// `$XDG_CONFIG_HOME`, or `~/.config`. Settings and autostart entries are below it.
pub fn config_home() -> Option<PathBuf> {
    resolve(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"))
}

fn resolve(xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    // The XDG specification says to ignore a relative path.
    let absolute = |value: Option<OsString>| value.map(PathBuf::from).filter(|p| p.is_absolute());
    absolute(xdg).or_else(|| absolute(home).map(|home| home.join(".config")))
}

pub struct FileStorage;

impl Storage for FileStorage {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        fs::read(path)
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let Some(parent) = path.parent() else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        fs::create_dir_all(parent)?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let temporary = parent.join(format!(
            ".settings-{}-{time}-{}.tmp",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        let result = (|| {
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temporary::Directory;
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    #[test]
    fn config_home_prefers_an_absolute_xdg_directory() {
        let value = |text: &str| Some(OsString::from(text));
        assert_eq!(resolve(value("/x"), value("/h")), Some("/x".into()));
        for ignored in [None, value(""), value("relative")] {
            assert_eq!(resolve(ignored, value("/h")), Some("/h/.config".into()));
        }
        assert_eq!(resolve(None, None), None);
    }

    #[test]
    fn replaces_with_a_private_file() {
        let directory = Directory::new();
        let path = directory.0.join("GHOrchestrator/settings.json");
        let missing = FileStorage.read(&path).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        for bytes in [&b"first"[..], b"{ damaged"] {
            FileStorage.replace(&path, bytes).unwrap();
            assert_eq!(FileStorage.read(&path).unwrap(), bytes);
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_an_unreadable_file_is_an_error() {
        let directory = Directory::new();
        let path = directory.0.join("settings.json");
        FileStorage.replace(&path, b"old").unwrap();
        let mode = |path: &Path, mode| fs::set_permissions(path, Permissions::from_mode(mode));

        mode(&directory.0, 0o500).unwrap();
        let written = FileStorage.replace(&path, b"new");
        mode(&directory.0, 0o700).unwrap();
        assert_eq!(written.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(FileStorage.read(&path).unwrap(), b"old");

        mode(&path, 0o000).unwrap();
        let read = FileStorage.read(&path);
        assert_eq!(read.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_failed_rename_leaves_no_temporary_file() {
        let directory = Directory::new();
        let path = directory.0.join("settings.json");
        fs::create_dir(&path).unwrap();
        assert!(FileStorage.replace(&path, b"new").is_err());
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    }
}
