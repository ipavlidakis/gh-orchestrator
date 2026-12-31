//! Tells test code by its path, for "Hide test files".

/// Folders that hold tests or their data.
const FOLDERS: [&str; 16] = [
    "test",
    "tests",
    "Tests",
    "__tests__",
    "spec",
    "specs",
    "androidTest",
    "testdata",
    "fixtures",
    "Fixtures",
    "__fixtures__",
    "mocks",
    "Mocks",
    "__mocks__",
    "snapshots",
    "__snapshots__",
];

/// Case matters: `Latest.java` and `contest.ts` are no tests.
pub fn is_test_path(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    let in_folder = folders
        .split('/')
        .any(|folder| FOLDERS.contains(&folder) || folder.ends_with("Tests"));
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    in_folder
        || ["_test", "_tests", "_spec", ".test", ".spec"]
            .iter()
            .any(|end| stem.ends_with(end))
        || matches!(extension, "swift" | "java" | "kt")
            && (stem.ends_with("Test") || stem.ends_with("Tests"))
        || extension == "py" && stem.starts_with("test_")
        || extension == "rs" && stem == "tests"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_are_told_from_product_code() {
        let tests = [
            "test/a.js",
            "pkg/tests/a.rs",
            "web/__tests__/a.tsx",
            "spec/models/user.rb",
            "pkg/store_test.go",
            "lib/user_spec.rb",
            "src/a.test.ts",
            "src/a.spec.js",
            "tools/test_build.py",
            "App/FooTests.swift",
            "AppTests/Helpers.swift",
            "src/main/FooTest.java",
            "FooTest.kt",
            "app/src/test/java/Foo.java",
            "app/src/androidTest/Foo.kt",
            "a/fixtures/data.json",
            "a/__mocks__/fs.js",
            "ui/__snapshots__/a.snap",
            "crate/src/view/tests.rs",
        ];
        let product = [
            "src/Latest.java",
            "src/contest.ts",
            "src/Latest.swift",
            "src/testing.ts",
            "src/attest/a.go",
            "src/protest.py",
            "src/latest/a.rs",
            "docs/specification.md",
            "src/fixture.rs",
            "Contests/a.txt",
            "test.md",
        ];
        for path in tests {
            assert!(is_test_path(path), "{path}");
        }
        for path in product {
            assert!(!is_test_path(path), "{path}");
        }
    }
}
