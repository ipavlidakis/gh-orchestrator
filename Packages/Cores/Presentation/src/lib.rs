#![forbid(unsafe_code)]

//! Navigation and paging shared by the read-only viewer and its fixtures.

pub mod menu;

use gh_models::dashboard::PullRequestAddress;
use gh_settings::Repository;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Conversation,
    Checks,
    Files,
    Comments,
    Merge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Anchor {
    Comment(String),
    File {
        digest: String,
        lines: Option<Lines>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub left: bool,
    pub first: u32,
    pub last: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub address: PullRequestAddress,
    pub section: Section,
    pub anchor: Option<Anchor>,
    pub original: String,
}

impl Link {
    /// Recognizes the PR root, /checks and /files with the corresponding GitHub
    /// anchors. The query stays opaque and the complete original is always retained.
    pub fn parse(original: &str) -> Option<Self> {
        if original
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        {
            return None;
        }
        let (scheme, rest) = original.split_once("://")?;
        let (host, rest) = rest.split_once('/')?;
        if !scheme.eq_ignore_ascii_case("https") || !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        let (path_query, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let path = path_query
            .split_once('?')
            .map_or(path_query, |(path, _)| path);
        let mut parts = path.strip_suffix('/').unwrap_or(path).split('/');
        let owner = parts.next()?;
        let repo = parts.next()?;
        if !owner
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !repo
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            || matches!(repo, "." | "..")
            || parts.next()? != "pull"
        {
            return None;
        }
        let number = positive(parts.next()?)?;
        let section = match parts.next() {
            None => Section::Conversation,
            Some("checks") => Section::Checks,
            Some("files") => Section::Files,
            _ => return None,
        };
        if parts.next().is_some() {
            return None;
        }
        let anchor = match (section, fragment) {
            (_, "") => None,
            (Section::Conversation, value) if is_comment(value) => {
                Some(Anchor::Comment(value.to_owned()))
            }
            (Section::Files, value) => Some(parse_file(value)?),
            _ => return None,
        };
        let repository = Repository::new(&owner.to_ascii_lowercase(), &repo.to_ascii_lowercase())?;
        Some(Self {
            address: PullRequestAddress { repository, number },
            section,
            anchor,
            original: original.to_owned(),
        })
    }

    pub fn github_url(&self, section: Section) -> String {
        if section == self.section {
            return self.original.clone();
        }
        self.canonical_url(section)
    }

    /// Opens the selected file on GitHub, preserving its supplied permalink
    /// when the selection still points to that file.
    pub fn github_file_url(&self, digest: &str) -> String {
        if matches!(&self.anchor, Some(Anchor::File { digest: current, .. }) if current == digest) {
            return self.original.clone();
        }
        format!("{}#diff-{digest}", self.canonical_url(Section::Files))
    }

    pub fn canonical_url(&self, section: Section) -> String {
        let suffix = match section {
            // GitHub shows comments and the merge box on the pull request page.
            Section::Conversation | Section::Comments | Section::Merge => "",
            Section::Checks => "/checks",
            Section::Files => "/files",
        };
        format!(
            "https://github.com/{}/pull/{}{suffix}",
            self.address.repository.full_name(),
            self.address.number
        )
    }
}

fn positive(text: &str) -> Option<u64> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse::<i64>().ok())
        .flatten()
        .filter(|number| *number > 0)
        .map(|number| number as u64)
}

fn is_comment(value: &str) -> bool {
    ["issuecomment-", "discussion_r", "pullrequestreview-"]
        .iter()
        .any(|prefix| value.strip_prefix(prefix).and_then(positive).is_some())
}

fn parse_file(value: &str) -> Option<Anchor> {
    let value = value.strip_prefix("diff-")?;
    let (digest, suffix) = value.split_at_checked(64)?;
    if !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let lines = if suffix.is_empty() {
        None
    } else {
        let (first, last) = suffix.split_once('-').unwrap_or((suffix, suffix));
        let side = first.as_bytes().first()?;
        if !matches!(side, b'L' | b'R') || last.as_bytes().first() != Some(side) {
            return None;
        }
        let first = u32::try_from(positive(&first[1..])?).ok()?;
        let last = u32::try_from(positive(&last[1..])?).ok()?;
        if first > last {
            return None;
        }
        Some(Lines {
            left: *side == b'L',
            first,
            last,
        })
    };
    Some(Anchor::File {
        digest: digest.to_ascii_lowercase(),
        lines,
    })
}

#[derive(Clone, Debug, Default)]
pub struct Paging {
    pub loaded: bool,
    pub next: Option<String>,
    seen: BTreeSet<String>,
}

impl Paging {
    /// Validates opaque server cursors before any page is committed. A first-page
    /// refresh can retain the old collection until a replacement is admitted.
    pub fn accept(
        &mut self,
        first: bool,
        has_next: bool,
        cursor: Option<String>,
        limit: usize,
    ) -> bool {
        if !first && self.next.is_none() {
            return false;
        }
        let next = if has_next {
            let Some(cursor) = cursor.filter(|cursor| !cursor.is_empty() && cursor.len() <= 2048)
            else {
                return false;
            };
            if !first && (self.seen.len() >= limit || self.seen.contains(&cursor)) {
                return false;
            }
            Some(cursor)
        } else {
            None
        };
        if first {
            self.seen.clear();
        }
        if let Some(cursor) = &next {
            self.seen.insert(cursor.clone());
        }
        self.next = next;
        self.loaded = true;
        true
    }
}
