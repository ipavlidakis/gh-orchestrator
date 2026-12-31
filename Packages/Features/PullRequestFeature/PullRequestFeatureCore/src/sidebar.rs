use super::{test_files::is_test_path, wire::File};
use serde::Serialize;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default)]
pub struct Sidebar {
    query: String,
    extensions: BTreeSet<String>,
    collapsed: BTreeSet<String>,
    epoch: u64,
    catalog: Option<(u64, usize)>,
    projection: Option<(u64, usize, u64)>,
    pub paths: Vec<String>,
    pub tree: Vec<Node>,
    available_extensions: BTreeSet<String>,
    pub viewed: usize,
    hide_tests: bool,
    /// Test files that a link led to. They stay although tests are hidden.
    revealed: BTreeSet<String>,
    /// The files that "Hide test files" takes out, and those that the search or the extension
    /// filter takes out.
    pub tests_hidden: usize,
    pub filtered_out: usize,
    pub visible_file: Option<String>,
}

pub enum Node {
    Folder {
        chain: Vec<String>,
        name: String,
        children: Vec<Node>,
    },
    File(usize),
}

#[derive(Default)]
struct Directory<'a> {
    folders: BTreeMap<&'a str, Self>,
    files: Vec<(usize, &'a str)>,
}

#[derive(Serialize)]
pub struct Controls<'a> {
    pub query: &'a str,
    pub available: &'a BTreeSet<String>,
    pub selected: &'a BTreeSet<String>,
}

impl Sidebar {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn controls(&self) -> Controls<'_> {
        Controls {
            query: &self.query,
            available: &self.available_extensions,
            selected: &self.extensions,
        }
    }

    pub fn hides_tests(&self) -> bool {
        self.hide_tests
    }

    pub fn set_hide_tests(&mut self, hide: bool) {
        if self.hide_tests != hide {
            self.hide_tests = hide;
            self.revealed.clear();
            self.epoch += 1;
        }
    }

    pub fn search(&mut self, query: String) {
        if self.query != query {
            self.query = query;
            self.epoch += 1;
        }
    }

    pub fn filter(&mut self, extension: Option<&str>) {
        if let Some(ext) = extension {
            if !self.extensions.remove(ext) {
                if !self.available_extensions.contains(ext) {
                    return;
                }
                self.extensions.insert(ext.to_owned());
            }
        } else if !self.extensions.is_empty() {
            self.extensions.clear();
        } else {
            return;
        }
        self.epoch += 1;
    }

    pub fn reveal_link(&mut self, path: &str) {
        if !matches(path, &self.query.trim().to_lowercase(), &self.extensions) {
            self.search(String::new());
            self.filter(None);
        }
        if is_test_path(path) && self.revealed.insert(path.to_owned()) {
            self.epoch += 1;
        }
        self.reveal_ancestors(path);
    }

    fn reveal_ancestors(&mut self, path: &str) {
        self.collapsed.retain(|folder| {
            !path
                .strip_prefix(folder.as_str())
                .is_some_and(|suffix| suffix.starts_with('/'))
        });
    }

    pub fn follow_visible(&mut self, path: &str) -> bool {
        if self.visible_file.as_deref() == Some(path) || !self.paths.iter().any(|file| file == path)
        {
            return false;
        }
        self.visible_file = Some(path.to_owned());
        self.reveal_ancestors(path);
        true
    }

    pub fn expanded(&self, chain: &[String]) -> bool {
        chain.iter().all(|path| !self.collapsed.contains(path))
    }

    pub fn toggle(&mut self, chain: &[String]) {
        if let Some(path) = chain.last() {
            if self.expanded(chain) {
                self.collapsed.insert(path.clone());
            } else {
                for path in chain {
                    self.collapsed.remove(path);
                }
            }
        }
    }

    pub fn refresh(
        &mut self,
        files: &[File],
        catalog_epoch: u64,
        compare: impl Fn(&str, &str) -> Ordering,
    ) {
        let catalog = (catalog_epoch, files.len());
        if self.catalog != Some(catalog) {
            self.catalog = Some(catalog);
            self.available_extensions = files.iter().map(|file| extension(&file.path)).collect();
        }
        self.viewed = files
            .iter()
            .filter(|file| file.viewer_viewed_state == "VIEWED")
            .count();
        let projection = (catalog.0, catalog.1, self.epoch);
        if self.projection == Some(projection) {
            return;
        }
        self.projection = Some(projection);
        let query = self.query.trim().to_lowercase();
        let mut root = Directory::default();
        // A search looks in every file.
        let hide_tests = self.hide_tests && query.is_empty();
        (self.tests_hidden, self.filtered_out) = (0, 0);
        for (index, file) in files.iter().enumerate() {
            if !matches(&file.path, &query, &self.extensions) {
                self.filtered_out += 1;
            } else if hide_tests && is_test_path(&file.path) && !self.revealed.contains(&file.path)
            {
                self.tests_hidden += 1;
            } else {
                root.insert(&file.path, index);
            }
        }
        self.paths.clear();
        self.tree = root.project("", &compare, &mut self.paths, files);
        if self
            .visible_file
            .as_ref()
            .is_some_and(|path| !self.paths.contains(path))
        {
            self.visible_file = None;
        }
    }
}

impl<'a> Directory<'a> {
    fn insert(&mut self, path: &'a str, index: usize) {
        let mut directory = self;
        let mut components = path.split('/').peekable();
        while let Some(component) = components.next() {
            if components.peek().is_none() {
                directory.files.push((index, component));
                break;
            }
            directory = directory.folders.entry(component).or_default();
        }
    }

    fn project(
        self,
        parent: &str,
        compare: &impl Fn(&str, &str) -> Ordering,
        paths: &mut Vec<String>,
        files: &[File],
    ) -> Vec<Node> {
        let mut folders: Vec<_> = self.folders.into_iter().collect();
        let mut leaves = self.files;
        let by_name = |left: &str, right: &str| compare(left, right).then_with(|| left.cmp(right));
        folders.sort_by(|(left, _), (right, _)| by_name(left, right));
        leaves.sort_by(|(_, left), (_, right)| by_name(left, right));
        let mut nodes = Vec::with_capacity(folders.len() + leaves.len());
        for (name, mut folder) in folders {
            let mut label = name.to_owned();
            let mut path = format!("{parent}{name}");
            let mut chain = vec![path.clone()];
            while folder.files.is_empty() && folder.folders.len() == 1 {
                let (child, directory) = folder.folders.pop_first().unwrap();
                label.push('/');
                label.push_str(child);
                path.push('/');
                path.push_str(child);
                chain.push(path.clone());
                folder = directory;
            }
            let children = folder.project(&format!("{path}/"), compare, paths, files);
            nodes.push(Node::Folder {
                chain,
                name: label,
                children,
            });
        }
        for (index, _) in leaves {
            paths.push(files[index].path.clone());
            nodes.push(Node::File(index));
        }
        nodes
    }
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map_or_else(String::new, str::to_lowercase)
}

fn matches(path: &str, query: &str, extensions: &BTreeSet<String>) -> bool {
    (extensions.is_empty() || extensions.contains(&extension(path)))
        && (query.is_empty() || path.to_lowercase().contains(query))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, viewed: bool) -> File {
        File {
            path: path.into(),
            additions: 1,
            deletions: 0,
            change_type: "MODIFIED".into(),
            viewer_viewed_state: if viewed { "VIEWED" } else { "UNVIEWED" }.into(),
        }
    }

    #[test]
    fn local_search_and_extension_choices_build_the_same_tree_and_pierre_order() {
        let files = [
            file("LICENSE", false),
            file("Sources/App/README.MD", false),
            file("Sources/App/Main.SWIFT", true),
            file("src/Script.sh", false),
        ];
        let mut sidebar = Sidebar::default();
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(
            sidebar.paths,
            [
                "Sources/App/Main.SWIFT",
                "Sources/App/README.MD",
                "src/Script.sh",
                "LICENSE"
            ]
        );
        assert_eq!(sidebar.viewed, 1);
        assert_eq!(
            sidebar.available_extensions,
            ["", "md", "sh", "swift"].map(str::to_owned).into()
        );
        let Node::Folder { name, children, .. } = &sidebar.tree[0] else {
            panic!("expected a folder")
        };
        assert_eq!(name, "Sources/App");
        assert!(matches!(children[0], Node::File(2)));

        sidebar.search("  APP/maIN ".into());
        sidebar.filter(Some("md"));
        sidebar.refresh(&files, 1, str::cmp);
        assert!(sidebar.paths.is_empty() && sidebar.tree.is_empty());
        sidebar.filter(Some("swift"));
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths, ["Sources/App/Main.SWIFT"]);

        sidebar.search(String::new());
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(
            sidebar.paths,
            ["Sources/App/Main.SWIFT", "Sources/App/README.MD"]
        );
        sidebar.filter(None);
        sidebar.filter(Some(""));
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths, ["LICENSE"]);
    }

    #[test]
    fn disclosure_survives_compaction_and_only_the_explicit_link_reveals_ancestors() {
        let files = [
            file("App/Sources/One.swift", true),
            file("App/Docs/Guide.md", false),
        ];
        let mut sidebar = Sidebar::default();
        sidebar.refresh(&files, 1, str::cmp);
        sidebar.toggle(&["App".into()]);
        sidebar.search("One.swift".into());
        sidebar.refresh(&files, 1, str::cmp);
        let Node::Folder { name, chain, .. } = &sidebar.tree[0] else {
            panic!("expected a folder")
        };
        assert_eq!(name, "App/Sources");
        assert!(!sidebar.expanded(chain));
        assert_eq!(sidebar.paths, ["App/Sources/One.swift"]);

        sidebar.filter(Some("swift"));
        sidebar.reveal_link("App/Docs/Guide.md");
        sidebar.refresh(&files, 1, str::cmp);
        assert!(sidebar.query.is_empty() && sidebar.extensions.is_empty());
        assert!(sidebar.expanded(&["App".into()]));
        assert_eq!(
            sidebar.paths,
            ["App/Docs/Guide.md", "App/Sources/One.swift"]
        );
    }

    #[test]
    fn hidden_tests_leave_the_tree_but_a_search_and_a_link_reach_them() {
        let files = [file("Tests/A.swift", true), file("B.swift", false)];
        let mut sidebar = Sidebar::default();
        sidebar.set_hide_tests(true);
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths, ["B.swift"]);
        // "Viewed" describes the whole pull request.
        assert_eq!((sidebar.tests_hidden, sidebar.viewed), (1, 1));
        sidebar.search("a.sw".into());
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths, ["Tests/A.swift"]);
        assert_eq!((sidebar.tests_hidden, sidebar.filtered_out), (0, 1));
        sidebar.search(String::new());
        sidebar.reveal_link("Tests/A.swift");
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths.len(), 2);
        sidebar.set_hide_tests(false);
        sidebar.set_hide_tests(true);
        sidebar.refresh(&files, 1, str::cmp);
        assert_eq!(sidebar.paths, ["B.swift"]);
    }

    #[test]
    fn viewport_follows_a_matching_file_without_resetting_filters_or_other_folders() {
        let files = [
            file("Sources/App/Main.swift", false),
            file("Tests/Unit/Checks.swift", true),
            file("Docs/Guide.md", false),
        ];
        let mut sidebar = Sidebar::default();
        sidebar.refresh(&files, 1, str::cmp);
        sidebar.filter(Some("swift"));
        sidebar.refresh(&files, 1, str::cmp);
        sidebar.toggle(&["Tests".into(), "Tests/Unit".into()]);
        sidebar.toggle(&["Sources".into(), "Sources/App".into()]);
        assert!(sidebar.follow_visible("Tests/Unit/Checks.swift"));
        assert_eq!(
            sidebar.visible_file.as_deref(),
            Some("Tests/Unit/Checks.swift")
        );
        assert!(sidebar.expanded(&["Tests/Unit".into()]));
        assert!(!sidebar.expanded(&["Sources/App".into()]));
        assert!(!sidebar.follow_visible("Docs/Guide.md"));
        assert!(!sidebar.follow_visible("Tests/Unit/Checks.swift"));
        assert_eq!(sidebar.paths.len(), 2);
        assert_eq!(sidebar.viewed, 1);
    }
}
