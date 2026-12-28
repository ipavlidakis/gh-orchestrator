//! The loaded checks, grouped by result.
use crate::{actions::check_status, state::CheckSlot, wire::Check};
use gh_models::checks::CheckStatus;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckGroup {
    Failing,
    Pending,
    Skipped,
    Other,
    Successful,
}

impl CheckGroup {
    pub const ALL: [Self; 5] = [
        Self::Failing,
        Self::Pending,
        Self::Skipped,
        Self::Other,
        Self::Successful,
    ];

    pub fn of(check: &Check) -> Self {
        match check_status(check) {
            status if status.is_failure() => Self::Failing,
            CheckStatus::Passed => Self::Successful,
            CheckStatus::Pending => Self::Pending,
            CheckStatus::Skipped => Self::Skipped,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Failing => "failing",
            Self::Pending => "pending",
            Self::Skipped => "skipped",
            Self::Other => "other",
            Self::Successful => "successful",
        }
    }
}

pub fn counts(checks: &[Check]) -> [usize; 5] {
    let mut counts = [0; 5];
    for check in checks {
        counts[CheckGroup::of(check) as usize] += 1;
    }
    counts
}

/// GitHub reports a required check that has not started as expected.
fn is_expected(check: &Check) -> bool {
    check.conclusion.is_none() && check.status == "EXPECTED"
}

/// "2 failing, 1 expected, 10 successful checks", with empty results left out.
pub fn tally(checks: &[Check]) -> String {
    let counts = counts(checks);
    let expected = checks.iter().filter(|check| is_expected(check)).count();
    let mut parts = Vec::new();
    for group in CheckGroup::ALL {
        let count = counts[group as usize];
        if group == CheckGroup::Pending {
            parts.push((count - expected, group.label()));
            parts.push((expected, "expected"));
        } else {
            parts.push((count, group.label()));
        }
    }
    let parts: Vec<_> = parts
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| format!("{count} {label}"))
        .collect();
    let noun = if checks.len() == 1 { "check" } else { "checks" };
    format!("{} {noun}", parts.join(", "))
}

/// The verdict line. Unloaded pages leave GitHub's combined state as the only verdict.
pub fn headline(slot: &CheckSlot, conflicts: bool) -> &'static str {
    let rows = &slot.rows;
    if !rows.paging.loaded {
        return "Checks are not loaded";
    }
    if rows.rows.is_empty() {
        return "No checks reported";
    }
    let counts = counts(&rows.rows);
    let combined = slot
        .rollup_state
        .as_deref()
        .map(|state| CheckStatus::from_github(state, None))
        .filter(|_| rows.paging.next.is_some());
    let failing =
        counts[CheckGroup::Failing as usize] > 0 || combined.is_some_and(CheckStatus::is_failure);
    let pending =
        counts[CheckGroup::Pending as usize] > 0 || combined == Some(CheckStatus::Pending);
    if conflicts && pending {
        "Checks awaiting conflict resolution"
    } else if failing {
        "Some checks were not successful"
    } else if pending {
        "Some checks haven’t completed yet"
    } else if rows.paging.next.is_some() && combined != Some(CheckStatus::Passed) {
        "Some checks are not loaded"
    } else if counts[CheckGroup::Other as usize] > 0 {
        "Checks completed"
    } else {
        "All checks have passed"
    }
}
