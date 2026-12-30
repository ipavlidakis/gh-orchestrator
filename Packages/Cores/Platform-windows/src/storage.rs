use gh_platform::Storage;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// `%APPDATA%`. The settings file is below it, and its access list is private to the user.
pub fn config_home() -> Option<PathBuf> {
    env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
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
    use std::os::windows::fs::OpenOptionsExt;

    /// An empty directory that is removed when dropped.
    struct Directory(PathBuf);

    impl Directory {
        fn new(name: &str) -> Self {
            let path = env::temp_dir().join(format!("gh-platform-{}-{name}", process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn replaces_the_file() {
        let directory = Directory::new("replace");
        let path = directory.0.join(r"GHOrchestrator\settings.json");
        let missing = FileStorage.read(&path).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        for bytes in [&b"first"[..], b"{ damaged"] {
            FileStorage.replace(&path, bytes).unwrap();
            assert_eq!(FileStorage.read(&path).unwrap(), bytes);
        }
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file_and_an_unreadable_file_is_an_error() {
        let directory = Directory::new("locked");
        let path = directory.0.join("settings.json");
        FileStorage.replace(&path, b"old").unwrap();
        // Share mode 1 lets others read but not replace or delete.
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(FileStorage.replace(&path, b"new").is_err());
        assert_eq!(FileStorage.read(&path).unwrap(), b"old");
        assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
        drop(holder);
        // Share mode 0 lets no other handle open the file.
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let error = FileStorage.read(&path).unwrap_err();
        assert_ne!(error.kind(), io::ErrorKind::NotFound);
        drop(holder);
    }
}
