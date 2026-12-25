//! Shared check presentation data. A bounded list of rows never determines the head verdict.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Pending,
    Passed,
    Failed,
    TimedOut,
    ActionRequired,
    Skipped,
    Cancelled,
    Neutral,
    Incomplete,
}

impl CheckStatus {
    pub fn from_github(status: &str, conclusion: Option<&str>) -> Self {
        match conclusion.unwrap_or(status).to_ascii_lowercase().as_str() {
            "pending"
            | "queued"
            | "waiting"
            | "requested"
            | "in_progress"
            | "expected"
            | "waiting_for_resource" => Self::Pending,
            "success" | "successful" => Self::Passed,
            "failure" | "failed" | "error" | "startup_failure" => Self::Failed,
            "timed_out" => Self::TimedOut,
            "action_required" => Self::ActionRequired,
            "skipped" => Self::Skipped,
            "cancelled" => Self::Cancelled,
            "neutral" => Self::Neutral,
            _ => Self::Incomplete,
        }
    }

    pub fn is_failure(self) -> bool {
        matches!(self, Self::Failed | Self::TimedOut | Self::ActionRequired)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Passed => "Passed",
            Self::Failed => "Failed",
            Self::TimedOut => "Timed out",
            Self::ActionRequired => "Action required",
            Self::Skipped => "Skipped",
            Self::Cancelled => "Cancelled",
            Self::Neutral => "Neutral",
            Self::Incomplete => "Result unavailable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckEntry {
    pub name: String,
    pub status: CheckStatus,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub context: Option<String>,
    /// Original GitHub or external provider destination.
    pub url: Option<String>,
}

impl CheckEntry {
    pub fn elapsed_seconds(&self) -> Option<i64> {
        let start = self.started_at_ms?;
        let finish = self.finished_at_ms?;
        finish
            .checked_sub(start)
            .filter(|delta| *delta >= 0)
            .map(|delta| delta / 1000)
    }
}

/// Keep metadata on one line and bound the rendered text, including external descriptions.
pub fn short_context(value: &str) -> Option<String> {
    let mut chars = value
        .split_whitespace()
        .flat_map(|word| word.chars().chain(std::iter::once(' ')));
    let mut prefix: String = chars.by_ref().take(161).collect();
    if prefix.ends_with(' ') {
        prefix.pop();
    } else if prefix.chars().count() > 160 {
        prefix.pop();
        prefix.push('…');
    }
    (!prefix.is_empty()).then_some(prefix)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckWorkflow {
    pub run: CheckEntry,
    pub jobs: Vec<CheckEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckDetails {
    pub workflows: Vec<CheckWorkflow>,
    pub entries: Vec<CheckEntry>,
    /// True only when the producer verified that history was not truncated.
    pub is_complete: bool,
}
