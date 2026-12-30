//! The review threads that the Comments section lists.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentFilter {
    All,
    #[default]
    Unresolved,
    /// Threads the viewer started or replied to.
    Mine,
}

impl CommentFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Unresolved, Self::Mine];

    pub fn title(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Unresolved => "Unresolved",
            Self::Mine => "Mine",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommentOptions {
    pub filter: CommentFilter,
    /// Lists only threads this person started.
    pub author: Option<String>,
    pub hide_outdated: bool,
    pub newest_first: bool,
}

/// One listed thread with its loaded comments.
#[derive(Clone, Copy)]
pub struct ThreadRow<'a> {
    pub thread: &'a Thread,
    /// None when GitHub withheld every comment or a deletion is still reloading the replies.
    pub first: Option<&'a Comment>,
    pub replies: usize,
    /// GitHub has more replies than this window loaded.
    pub more_replies: bool,
    latest: f64,
    mine: bool,
}

impl ThreadRow<'_> {
    pub fn line(&self) -> Option<u32> {
        self.thread.line.or(self.thread.original_line)
    }

    fn author(&self) -> Option<&str> {
        self.first?
            .author
            .as_ref()
            .map(|author| author.login.as_str())
    }

    fn matches(&self, filter: CommentFilter) -> bool {
        match filter {
            CommentFilter::All => true,
            CommentFilter::Unresolved => !self.thread.is_resolved,
            CommentFilter::Mine => self.mine,
        }
    }
}

impl State {
    fn thread_rows(&self) -> impl Iterator<Item = ThreadRow<'_>> {
        self.threads.rows.iter().map(|thread| {
            let list = self.replies.get(&thread.id);
            let comments = list.map_or(&[][..], |list| &list.rows);
            ThreadRow {
                thread,
                first: comments.first(),
                replies: comments.len().saturating_sub(1),
                more_replies: list.is_some_and(|list| list.paging.next.is_some()),
                latest: comments
                    .iter()
                    .map(|comment| comment.created_at)
                    .fold(f64::MIN, f64::max),
                mine: comments
                    .iter()
                    .any(|comment| comment.viewer_did_author == Some(true)),
            }
        })
    }

    /// The people who started a loaded thread.
    pub fn comment_authors(&self) -> BTreeSet<&str> {
        self.threads
            .rows
            .iter()
            .filter_map(|thread| {
                let comment = self.replies.get(&thread.id)?.rows.first()?;
                Some(comment.author.as_ref()?.login.as_str())
            })
            .collect()
    }

    /// Threads by file and line, or by their latest comment.
    pub fn listed_threads(&self, options: &CommentOptions) -> Vec<ThreadRow<'_>> {
        let mut rows: Vec<_> = self
            .thread_rows()
            .filter(|row| {
                row.matches(options.filter)
                    && !(options.hide_outdated && row.thread.is_outdated)
                    && options
                        .author
                        .as_deref()
                        .is_none_or(|author| row.author() == Some(author))
            })
            .collect();
        if options.newest_first {
            rows.sort_by(|first, second| second.latest.total_cmp(&first.latest));
        } else {
            rows.sort_by(|first, second| {
                (&first.thread.path, first.line()).cmp(&(&second.thread.path, second.line()))
            });
        }
        rows
    }

    /// Whether the complete file list no longer has this path.
    pub fn is_file_gone(&self, path: &str) -> bool {
        let files = &self.files;
        files.paging.loaded
            && files.paging.next.is_none()
            && files.rows.len() >= self.changed_files
            && !files.rows.iter().any(|file| file.path == path)
    }

    /// The heading and the advice of an empty list.
    pub fn no_threads_text(&self) -> (&'static str, &'static str) {
        if self.threads.paging.next.is_some() {
            (
                "Not all comments are loaded",
                "The loaded comments have no match. Load more to see the others.",
            )
        } else if self.threads.rows.is_empty() {
            (
                "No review comments yet",
                "Request a review to get feedback on your changes.",
            )
        } else {
            (
                "No matching comments",
                "Select All or change the filter to see other threads.",
            )
        }
    }

    /// The permalink of one thread in Files changed. An outdated thread has no current line.
    /// A thread whose file left the diff opens in Conversation.
    pub fn thread_url(&self, id: &str, digest: impl Fn(&str) -> Option<String>) -> Option<String> {
        let thread = self.threads.rows.iter().find(|row| row.id == id)?;
        if self.is_file_gone(&thread.path)
            && let Some(comment) = self.replies.get(id).and_then(|list| list.rows.first())
        {
            return Some(comment.url.clone());
        }
        let digest = digest(&thread.path)?;
        let line = thread
            .line
            .filter(|_| !thread.is_outdated)
            .map(|line| {
                let side = if thread.diff_side.as_deref() == Some("LEFT") {
                    "L"
                } else {
                    "R"
                };
                format!("{side}{line}")
            })
            .unwrap_or_default();
        let files = self.link.canonical_url(Section::Files);
        Some(format!("{files}#diff-{digest}{line}"))
    }

    /// For a host without a file digest, which `thread_url` needs: Files changed at the
    /// file and line of the thread, or its comment when the file left the diff.
    pub fn show_thread(&mut self, id: &str) {
        let Some(thread) = self.threads.rows.iter().find(|row| row.id == id) else {
            return;
        };
        let path = thread.path.clone();
        if self.is_file_gone(&path) {
            let comments = self.replies.get(id).map(|list| &list.rows);
            let first = comments.unwrap_or(&thread.comments.nodes).first();
            if let Some(link) = first.and_then(|comment| Link::parse(&comment.url)) {
                self.present(link);
            }
            return;
        }
        let line = thread.line.filter(|_| !thread.is_outdated);
        let lines = line.map(|line| Lines {
            left: thread.diff_side.as_deref() == Some("LEFT"),
            first: line,
            last: line,
        });
        self.select_section(Section::Files);
        self.pending = None;
        self.collapsed.remove(&path);
        self.expanded.insert(path.clone());
        self.selected = Some(FileFocus { path, lines });
        self.navigation += 1;
        self.load_selected_patch();
    }
}
