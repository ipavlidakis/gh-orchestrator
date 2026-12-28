//! The sidebar filter for the conversation timeline.
use crate::state::State;
use crate::wire::Activity;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityFilter {
    Commits,
    BranchChanges,
    Comments,
}

impl ActivityFilter {
    pub const ALL: [Self; 3] = [Self::Commits, Self::BranchChanges, Self::Comments];

    pub fn title(self) -> &'static str {
        match self {
            Self::Commits => "Commits",
            Self::BranchChanges => "Base changes and force pushes",
            Self::Comments => "Comments",
        }
    }

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Commits => "smallcircle.filled.circle",
            Self::BranchChanges => "arrow.triangle.branch",
            Self::Comments => "bubble.left.and.bubble.right",
        }
    }
}

impl State {
    pub fn set_activity_filter(&mut self, filter: Option<ActivityFilter>) {
        if self.activity_filter != filter {
            self.activity_filter = filter;
            self.conversation_version += 1;
        }
    }

    /// The loaded events that `filter` keeps. Comments count each reply.
    pub fn activity_count(&self, filter: ActivityFilter) -> usize {
        let rows = self.activity.rows.iter();
        if filter == ActivityFilter::Comments {
            let replies: usize = self
                .threads
                .rows
                .iter()
                .filter_map(|thread| self.replies.get(&thread.id))
                .map(|list| list.rows.len())
                .sum();
            replies + rows.filter(|row| has_comment(row)).count()
        } else {
            rows.filter(|row| kind(row) == Some(filter)).count()
        }
    }

    /// Whether GitHub has more events than this window loaded.
    pub fn activity_is_partial(&self, filter: ActivityFilter) -> bool {
        self.activity.paging.next.is_some()
            || (filter == ActivityFilter::Comments
                && (self.threads.paging.next.is_some()
                    || self.replies.values().any(|list| list.paging.next.is_some())))
    }

    /// The timeline rows that the current filter leaves out.
    pub fn hidden_activity(&self) -> Vec<&str> {
        let Some(filter) = self.activity_filter else {
            return Vec::new();
        };
        let comments = filter == ActivityFilter::Comments;
        let discussed: BTreeSet<_> = self
            .threads
            .rows
            .iter()
            .filter_map(|thread| thread.comments.nodes.first()?.pull_request_review.as_ref())
            .map(|review| review.id.as_str())
            .collect();
        let events = self.activity.rows.iter().filter(|row| {
            if comments {
                !has_comment(row) && !discussed.contains(row.id.as_str())
            } else {
                kind(row) != Some(filter)
            }
        });
        let replies = self
            .replies
            .values()
            .filter(|_| !comments)
            .flat_map(|list| &list.rows)
            .map(|comment| comment.id.as_str());
        events.map(|row| row.id.as_str()).chain(replies).collect()
    }

    /// Scrolls the timeline to one comment. A filter that hides it is cleared.
    pub fn focus_comment(&mut self, id: String) {
        if self.hidden_activity().contains(&id.as_str()) {
            self.set_activity_filter(None);
        }
        self.comment_focus = Some(id);
        self.comment_navigation += 1;
    }
}

fn has_comment(row: &Activity) -> bool {
    match row.kind.as_str() {
        "IssueComment" => true,
        "PullRequestReview" => !row.body.trim().is_empty(),
        _ => false,
    }
}

fn kind(row: &Activity) -> Option<ActivityFilter> {
    match row.kind.as_str() {
        "PullRequestCommit" => Some(ActivityFilter::Commits),
        "HeadRefForcePushedEvent"
        | "BaseRefForcePushedEvent"
        | "BaseRefChangedEvent"
        | "AutomaticBaseChangeSucceededEvent" => Some(ActivityFilter::BranchChanges),
        _ => None,
    }
}
