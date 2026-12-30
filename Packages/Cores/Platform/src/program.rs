use std::{ffi::OsStr, path::PathBuf};

/// `name` in each absolute entry of `PATH`, in its order. A relative or empty
/// entry would depend on the folder that the app started in.
pub fn path_locations(path: &OsStr, name: &str) -> Vec<PathBuf> {
    std::env::split_paths(path)
        .filter(|entry| entry.is_absolute())
        .map(|entry| entry.join(name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn path_gives_only_absolute_entries() {
        let first = std::env::temp_dir().join("one");
        let second = std::env::temp_dir().join("two");
        let path = std::env::join_paths([
            first.as_path(),
            Path::new(""),
            Path::new("relative/bin"),
            Path::new("."),
            second.as_path(),
        ])
        .unwrap();
        assert_eq!(
            path_locations(&path, "tool"),
            [first.join("tool"), second.join("tool")]
        );
    }
}
