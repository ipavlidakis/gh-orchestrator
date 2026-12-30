//! The rows of the page, read back as values.

use super::conversation;
use crate::{state::State, wire::Actor};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

/// The fields of a row of the page that a view without the page draws.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageRow {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub time: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub url: Option<String>,
    pub author: Option<Actor>,
    pub default_expanded: bool,
    #[serde(rename = "parentID")]
    pub parent_id: Option<String>,
    #[serde(rename = "threadID")]
    pub thread_id: String,
    pub file_path: String,
    pub child_count: usize,
    pub review_state: Option<String>,
    pub is_resolved: bool,
    pub badge_resolved: bool,
    pub is_thread_end: bool,
    pub has_more_replies: bool,
}

/// The rows of the page, and the ids that the activity filter hides.
pub fn page_rows(
    state: &State,
    relative_time: impl Fn(f64) -> String,
) -> (Vec<PageRow>, HashSet<String>) {
    let mut page = conversation(state, false, relative_time);
    let hidden = serde_json::from_value(page["hidden"].take()).unwrap_or_default();
    let rows: Vec<Value> = serde_json::from_value(page["rows"].take()).unwrap_or_default();
    (read(rows), hidden)
}

/// One row at a time: an unexpected value from GitHub loses its row, not the app.
fn read(rows: Vec<Value>) -> Vec<PageRow> {
    let read = |row| {
        let row = serde_json::from_value::<PageRow>(row);
        debug_assert!(row.is_ok(), "a row of the page: {:?}", row.as_ref().err());
        row.ok()
    };
    rows.into_iter().filter_map(read).collect()
}
