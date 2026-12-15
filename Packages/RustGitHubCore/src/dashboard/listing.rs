use super::projection::{MAX_KEY_TEXT, MAX_MATCHES};
use crate::reads::{Origin, ReadKind, ReadRequest};
use std::collections::HashSet;
use std::fmt::Write;

const QUERY: &str = include_str!("listing.graphql");
/// Scope for a collapsed listing. Authored and review-requested searches are global.
#[derive(Clone, Copy)]
pub enum ListingCategory<'a> {
    Authored,
    ReviewRequested,
    /// Full owner/name addresses in configured order.
    Observed(&'a [&'a str]),
}

/// A malformed listing input or page. A failed page terminates its pager.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListingError {
    /// An observed repository is not a valid GitHub owner/name address.
    InvalidRepository,
    /// The reported match count exceeds GitHub's available search results.
    SearchCap,
    /// The page claims a successor but its cursor is absent, invalid or already used.
    InvalidCursor,
    /// The listing exhausted the pilot's bound on the number of pages.
    PageLimit,
    /// A page was supplied after the listing finished.
    Finished,
}

enum Position {
    First,
    After(String),
    Finished,
}

/// Plans only the collapsed GraphQL requests for one listing.
///
/// The driver owns the pinned authenticated scope, response decoding and page
/// projection. It drops the pager on cancellation or scope retirement.
pub struct ListingPager {
    origin: Origin,
    target: String,
    document: String,
    search_terms: String,
    position: Position,
    seen_cursors: HashSet<String>,
}

impl ListingPager {
    pub(super) fn has_request(&self) -> bool {
        !matches!(self.position, Position::Finished)
    }

    /// Starts a listing at the configured GraphQL endpoint. Returns `None` for
    /// an empty observed scope, before the driver needs to admit a read.
    /// Clamps page size to GitHub's 1–100 range.
    pub fn new(
        origin: Origin,
        target: impl Into<String>,
        category: ListingCategory<'_>,
        page_size: i64,
    ) -> Result<Option<Self>, ListingError> {
        let qualifiers = match category {
            ListingCategory::Authored => "author:@me".into(),
            ListingCategory::ReviewRequested => "review-requested:@me".into(),
            ListingCategory::Observed([]) => return Ok(None),
            ListingCategory::Observed(repositories) => {
                let mut qualifiers = Vec::with_capacity(repositories.len());
                for repository in repositories {
                    let (owner, name) = repository_parts(repository)
                        .ok_or(ListingError::InvalidRepository)?;
                    qualifiers.push(format!("repo:{owner}/{name}"));
                }
                qualifiers.join(" ")
            }
        };
        Ok(Some(Self {
            origin,
            target: target.into(),
            document: QUERY
                .trim_end()
                .replace("PAGE_SIZE", &page_size.clamp(1, 100).to_string()),
            search_terms: format!("is:pr is:open {qualifiers} archived:false sort:updated-desc"),
            position: Position::First,
            seen_cursors: HashSet::new(),
        }))
    }

    /// Returns the current request, or `None` after completion or a paging error.
    /// The caller admits this request through its pinned authenticated read scope.
    pub fn request(&self) -> Option<ReadRequest> {
        let cursor = match &self.position {
            Position::First => None,
            Position::After(cursor) => Some(cursor),
            Position::Finished => return None,
        };
        let mut body = String::from("{\"query\":");
        append_json_string(&mut body, &self.document);
        body.push_str(",\"variables\":{");
        // Swift's sorted-key encoder omits a nil optional cursor on page one.
        if let Some(cursor) = cursor {
            body.push_str("\"cursor\":");
            append_json_string(&mut body, cursor);
            body.push(',');
        }
        body.push_str("\"searchQuery\":");
        append_json_string(&mut body, &self.search_terms);
        body.push_str("}}");

        Some(
            ReadRequest::new(
                self.origin.clone(),
                self.target.clone(),
                "listDashboardPullRequests",
                ReadKind::GraphQl,
                Some(body.into_bytes()),
            )
            .with_header("content-type", "application/json"),
        )
    }

    /// Consumes page metadata once for the current admitted request. An accepted
    /// last page terminates the listing even if it supplies an end cursor.
    pub fn advance(
        &mut self,
        issue_count: i64,
        has_next_page: bool,
        end_cursor: Option<&str>,
    ) -> Result<(), ListingError> {
        if matches!(self.position, Position::Finished) {
            return Err(ListingError::Finished);
        }
        self.position = Position::Finished;
        if issue_count > MAX_MATCHES as i64 {
            return Err(ListingError::SearchCap);
        }
        if !has_next_page {
            return Ok(());
        }
        let cursor = end_cursor
            .filter(|cursor| !cursor.is_empty() && cursor.len() <= MAX_KEY_TEXT)
            .ok_or(ListingError::InvalidCursor)?;
        if !self.seen_cursors.insert(cursor.into()) {
            return Err(ListingError::InvalidCursor);
        }
        if self.seen_cursors.len() >= MAX_MATCHES {
            return Err(ListingError::PageLimit);
        }
        self.position = Position::After(cursor.into());
        Ok(())
    }
}

pub(super) fn repository_parts(input: &str) -> Option<(&str, &str)> {
    let (owner, name) = input.split_once('/')?;
    let (owner, name) = (owner.trim(), name.trim());
    (valid_repository_component(owner) && valid_repository_component(name)).then_some((owner, name))
}

fn valid_repository_component(component: &str) -> bool {
    !matches!(component, "" | "." | "..")
        && component
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

// Match the Swift request representation, including its default solidus escaping.
fn append_json_string(output: &mut String, text: &str) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '/' => output.push_str("\\/"),
            '\u{08}' => output.push_str("\\b"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\u{0c}' => output.push_str("\\f"),
            '\r' => output.push_str("\\r"),
            '\u{00}'..='\u{1f}' => write!(output, "\\u{:04x}", character as u32).unwrap(),
            _ => output.push(character),
        }
    }
    output.push('"');
}
