//! The sidebar filter for the conversation timeline.
use crate::state::State;
use crate::wire::Activity;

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
            Self::Comments => "Comments and reviews",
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

    /// The timeline entries of one kind. GitHub's total does not count the replies inside a review.
    pub fn activity_count(&self, filter: ActivityFilter) -> usize {
        let total = self.summary.as_ref().and_then(|summary| match filter {
            ActivityFilter::Commits => summary.timeline_commits,
            ActivityFilter::BranchChanges => summary.timeline_ref_changes,
            ActivityFilter::Comments => summary.timeline_comments,
        });
        total.map_or_else(
            || {
                let rows = self.activity.rows.iter();
                rows.filter(|row| kind(row) == Some(filter)).count()
            },
            |total| total.filtered_count,
        )
    }

    /// The timeline rows that the current filter leaves out.
    pub fn hidden_activity(&self) -> Vec<&str> {
        let Some(filter) = self.activity_filter else {
            return Vec::new();
        };
        let comments = filter == ActivityFilter::Comments;
        let events = self.activity.rows.iter();
        let events = events.filter(|row| kind(row) != Some(filter));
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

fn kind(row: &Activity) -> Option<ActivityFilter> {
    match row.kind.as_str() {
        "PullRequestCommit" => Some(ActivityFilter::Commits),
        "IssueComment" | "PullRequestReview" => Some(ActivityFilter::Comments),
        _ if row.is_ref_change() => Some(ActivityFilter::BranchChanges),
        _ => None,
    }
}
