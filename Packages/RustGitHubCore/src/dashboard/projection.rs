use std::collections::HashSet;

pub(super) const MAX_MATCHES: usize = 1_000;
pub(super) const MAX_PAGE_ROWS: usize = 100;
pub(super) const MAX_KEY_TEXT: usize = 4_096;

/// Review verdict for a collapsed row.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Review {
    #[default]
    None,
    Required,
    Approved,
    ChangesRequested,
}

/// Mergeability verdict for a collapsed row.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mergeable {
    #[default]
    Unknown,
    Mergeable,
    Conflicting,
}

/// Check verdict for the reported head.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Check {
    None,
    #[default]
    Unavailable,
    Pending,
    Passing,
    Failing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProjectionError {
    Bounds,
    NullRow,
    Repository,
    RequiredFields,
    Number,
}

pub(super) struct RowInput<'a> {
    pub number: i64,
    pub repository_key: Result<&'a str, ProjectionError>,
    pub head: Result<&'a str, ProjectionError>,
    pub commit_oid: Result<&'a str, ProjectionError>,
    pub rollup_state: Result<&'a str, ProjectionError>,
    pub review_decision: Result<&'a str, ProjectionError>,
    pub mergeable: Result<&'a str, ProjectionError>,
    pub is_null: bool,
    pub is_pull_request: bool,
    pub is_forbidden: bool,
    pub is_head_withheld: bool,
    pub are_checks_withheld: bool,
    pub has_required_fields: bool,
    pub rollup_is_absent: bool,
}

#[derive(Default)]
pub(super) struct Selection {
    pub include: bool,
    pub retain_head: bool,
    pub review: Review,
    pub mergeable: Mergeable,
    pub checks: Check,
}

#[derive(Default)]
pub(super) struct Projection {
    rows: HashSet<(String, i64)>,
}

impl Projection {
    pub(super) fn select(&mut self, row: RowInput<'_>) -> Result<Selection, ProjectionError> {
        if row.is_forbidden {
            return Ok(Selection::default());
        }
        if row.is_null {
            return Err(ProjectionError::NullRow);
        }
        if !row.is_pull_request {
            return Ok(Selection::default());
        }
        let repository = row.repository_key?;
        if repository.is_empty() || repository.len() > MAX_KEY_TEXT {
            return Err(ProjectionError::Repository);
        }
        if !row.has_required_fields {
            return Err(ProjectionError::RequiredFields);
        }
        if row.number <= 0 {
            return Err(ProjectionError::Number);
        }

        let head = row.head?;
        let commit = row.commit_oid?;
        let has_head = !row.is_head_withheld
            && matches!(head.len(), 40 | 64)
            && head.bytes().all(|byte| byte.is_ascii_hexdigit());
        let checks = if has_head && !row.are_checks_withheld && head.eq_ignore_ascii_case(commit) {
            if row.rollup_is_absent {
                Check::None
            } else {
                match row.rollup_state? {
                    "SUCCESS" => Check::Passing,
                    "EXPECTED" | "PENDING" => Check::Pending,
                    "ERROR" | "FAILURE" => Check::Failing,
                    _ => Check::Unavailable,
                }
            }
        } else {
            Check::Unavailable
        };
        let review = match row.review_decision? {
            "REVIEW_REQUIRED" => Review::Required,
            "APPROVED" => Review::Approved,
            "CHANGES_REQUESTED" => Review::ChangesRequested,
            _ => Review::None,
        };
        let mergeable = match row.mergeable? {
            "MERGEABLE" => Mergeable::Mergeable,
            "CONFLICTING" => Mergeable::Conflicting,
            _ => Mergeable::Unknown,
        };
        let include = self.rows.insert((repository.into(), row.number));
        if self.rows.len() > MAX_MATCHES {
            return Err(ProjectionError::Bounds);
        }
        Ok(Selection {
            include,
            retain_head: has_head,
            review,
            mergeable,
            checks,
        })
    }
}
