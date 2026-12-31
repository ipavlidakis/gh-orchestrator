//! The status card between the title and the description of the Conversation.
use crate::{
    checks::{CheckGroup, counts, headline, tally},
    review::{LifecycleChange, MergeAction, MergeMethod, MergeRequest},
    reviewers::ReviewStatus,
    state::{MergeStatus, Resource, State},
};
use gh_models::checks::CheckStatus;
use gh_presentation::Section;
use serde_json::{Value, json};

/// An action of the card. The Merge status section has the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StatusAction {
    /// The request is absent while GitHub would refuse the merge.
    Merge(&'static str, Option<MergeRequest>),
    Lifecycle(LifecycleChange),
    Browser(&'static str, String),
}

impl StatusAction {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Merge(title, _) | Self::Browser(title, _) => title,
            Self::Lifecycle(change) => change.title(),
        }
    }
}

/// The buttons of the card, in their order: one at most, but a draft with
/// conflicts can also be marked ready. `chosen` and `bypass` are the choices the
/// viewer made in the Merge status section.
pub fn status_action(
    state: &State,
    chosen: Option<MergeMethod>,
    bypass: bool,
) -> Vec<StatusAction> {
    let first = first_action(state, chosen, bypass);
    let draft = state
        .summary
        .as_ref()
        .is_some_and(|summary| summary.is_draft);
    let ready = LifecycleChange::ReadyForReview;
    let ready = (state.merge_status() == MergeStatus::Conflicts
        && draft
        && state.lifecycle_changes().contains(&ready))
    .then_some(StatusAction::Lifecycle(ready));
    first.into_iter().chain(ready).collect()
}

fn first_action(state: &State, chosen: Option<MergeMethod>, bypass: bool) -> Option<StatusAction> {
    let summary = state.summary.as_ref()?;
    let lifecycle = |change| {
        let allowed = state.lifecycle_changes().contains(&change);
        allowed.then_some(StatusAction::Lifecycle(change))
    };
    let url = state.link.canonical_url(Section::Conversation);
    match state.merge_status() {
        MergeStatus::Draft => return lifecycle(LifecycleChange::ReadyForReview),
        MergeStatus::Closed => return lifecycle(LifecycleChange::Reopen),
        MergeStatus::Merged => return None,
        MergeStatus::Conflicts => {
            return Some(StatusAction::Browser(
                "Resolve conflicts",
                format!("{url}/conflicts"),
            ));
        }
        MergeStatus::Ready | MergeStatus::Blocked | MergeStatus::Unknown => {}
    }
    if let Some(auto) = &summary.auto_merge_request {
        let request =
            state.merge_request(MergeAction::DisableAutoMerge {}, auto.merge_method, false);
        // The button stays, disabled, while the summary reloads.
        return (summary.viewer_can_disable_auto_merge == Some(true))
            .then_some(StatusAction::Merge("Disable auto-merge", request));
    }
    if !state.can_write() {
        return None;
    }
    if summary.is_merge_queue_enabled == Some(true) {
        return Some(StatusAction::Browser("Open merge queue on GitHub", url));
    }
    let method = state.merge_method(chosen)?;
    let bypass = bypass && state.can_bypass_rules();
    let request = state.merge_request(MergeAction::Merge {}, method, bypass);
    let title = request.as_ref().map_or(method.title(), MergeRequest::title);
    Some(StatusAction::Merge(title, request))
}

fn reason(state: &State, status: MergeStatus) -> String {
    if let Some((progress, _)) = state.merge_progress() {
        return progress.into();
    }
    let base = state
        .summary
        .as_ref()
        .map_or("the base branch", |summary| &summary.base_ref_name);
    let summary = state.summary.as_ref();
    let open = !matches!(status, MergeStatus::Merged | MergeStatus::Closed);
    if open && summary.is_some_and(|summary| summary.auto_merge_request.is_some()) {
        return "Auto-merge is on. GitHub merges when the requirements are met.".into();
    }
    match status {
        MergeStatus::Conflicts => "Resolve the merge conflicts before this can merge.".into(),
        MergeStatus::Merged => format!("This pull request was merged into {base}."),
        MergeStatus::Ready
            if summary.is_some_and(|summary| summary.is_merge_queue_enabled == Some(true)) =>
        {
            "This branch uses a merge queue.".into()
        }
        _ => state.merge_reasons().into_iter().next().unwrap_or_default(),
    }
}

const CHANGES: &str = "changes requested";

/// One result in a tile: its count, its name and its colour.
type Part = (usize, &'static str, &'static str);

struct Tile<'a> {
    title: &'static str,
    /// The section the tile opens.
    section: Option<Section>,
    noun: &'static str,
    parts: Vec<Part>,
    loaded: bool,
    more: bool,
    resources: &'a [Resource],
}

impl Tile<'_> {
    fn json(self, state: &State) -> Value {
        let parts: Vec<_> = self.parts.into_iter().filter(|part| part.0 > 0).collect();
        let plus = if self.more { "+" } else { "" };
        let failed = self
            .resources
            .iter()
            .any(|row| state.errors.contains_key(row));
        // Quiet results, such as skipped checks, lead only when there is nothing else.
        let lead = parts.iter().find(|part| part.2 != "secondary");
        let text = match lead.or(parts.first()) {
            _ if !self.loaded => if failed { "Not loaded" } else { "Loading…" }.to_owned(),
            Some((1, name, _)) if !self.more && *name == CHANGES => "Changes requested".into(),
            Some((count, name, _)) => format!("{count}{plus} {name}"),
            None if self.more => "Not all loaded".into(),
            None => format!("No {}", self.noun),
        };
        // A failed read leaves the earlier results in place, so the tile must say so.
        let note = match (failed, self.more) {
            _ if !self.loaded => None,
            (true, _) => Some("Could not refresh"),
            (false, more) => more.then_some("More not loaded"),
        };
        let all: Vec<_> = parts
            .iter()
            .map(|(count, name, _)| format!("{count} {name}"))
            .collect();
        let detail = if all.is_empty() || !self.loaded {
            text.clone()
        } else {
            all.join(", ")
        };
        let segments: Vec<_> = parts
            .iter()
            .filter(|_| self.loaded)
            .map(|(count, _, tint)| json!({"count":count, "tint":tint}))
            .collect();
        json!({
            "title":self.title, "section":self.section.map(section_id),
            "text":text, "note":note, "detail":detail, "segments":segments,
            "more":self.more, "rest":"secondary",
        })
    }
}

fn section_id(section: Section) -> &'static str {
    match section {
        Section::Checks => "checks",
        Section::Comments => "comments",
        _ => "merge",
    }
}

/// The sections that the card can open.
pub fn status_section(id: &str) -> Option<Section> {
    [Section::Checks, Section::Comments, Section::Merge]
        .into_iter()
        .find(|section| section_id(*section) == id)
}

/// The colour of a check result, shared with the ring in the Merge status section.
pub fn check_tint(group: CheckGroup) -> &'static str {
    match group {
        CheckGroup::Failing => "danger",
        CheckGroup::Pending => "warning",
        CheckGroup::Skipped | CheckGroup::Other => "secondary",
        CheckGroup::Successful => "success",
    }
}

fn checks_tile(state: &State) -> Value {
    let slot = &state.checks;
    let rows = &slot.rows;
    let counts = counts(&rows.rows);
    let mut tile = Tile {
        title: "Checks",
        section: Some(Section::Checks),
        noun: "checks",
        parts: CheckGroup::ALL
            .map(|group| (counts[group as usize], group.label(), check_tint(group)))
            .into(),
        loaded: rows.paging.loaded,
        more: rows.paging.next.is_some(),
        resources: &[Resource::Checks],
    }
    .json(state);
    if !rows.paging.loaded || rows.rows.is_empty() {
        return tile;
    }
    let conflicts = state.merge_status() == MergeStatus::Conflicts;
    tile["detail"] = format!("{}. {}", headline(slot, conflicts), tally(&rows.rows)).into();
    // GitHub's combined state can report a failure on a page that is not loaded.
    if rows.paging.next.is_some() && counts[CheckGroup::Failing as usize] == 0 {
        let combined = slot.rollup_state.as_deref();
        let (text, tint) = match combined.map(|value| CheckStatus::from_github(value, None)) {
            Some(value) if value.is_failure() => ("Some failing", "danger"),
            Some(CheckStatus::Pending) if counts[CheckGroup::Pending as usize] == 0 => {
                ("Some pending", "warning")
            }
            _ => return tile,
        };
        tile["text"] = text.into();
        // The hatched part of the bar stands for the pages that are not loaded.
        tile["rest"] = tint.into();
    }
    tile
}

fn comments_tile(state: &State) -> Value {
    let threads = &state.threads;
    let resolved = threads.rows.iter().filter(|row| row.is_resolved).count();
    Tile {
        title: "Comments",
        section: Some(Section::Comments),
        noun: "threads",
        parts: vec![
            (threads.rows.len() - resolved, "unresolved", "warning"),
            (resolved, "resolved", "success"),
        ],
        loaded: threads.paging.loaded,
        more: threads.paging.next.is_some(),
        resources: &[Resource::Threads],
    }
    .json(state)
}

fn approvals_tile(state: &State) -> Value {
    let reviewers = state.reviewers();
    let count = |status| reviewers.iter().filter(|row| row.status == status).count();
    let requests = state.current_requests();
    let activity = &state.activity.paging;
    Tile {
        title: "Approvals",
        section: None,
        noun: "reviews",
        parts: vec![
            (count(ReviewStatus::ChangesRequested), CHANGES, "danger"),
            (count(ReviewStatus::Approved), "approved", "success"),
            (count(ReviewStatus::Pending), "pending", "warning"),
        ],
        loaded: activity.loaded,
        more: activity.next.is_some()
            || requests.is_some_and(|requests| requests.page_info.has_next_page),
        resources: &[Resource::Activity, Resource::ReviewRequests],
    }
    .json(state)
}

/// The document draws this value and adds no policy of its own.
pub fn status(state: &State, chosen: Option<MergeMethod>, bypass: bool) -> Value {
    let Some(summary) = &state.summary else {
        return Value::Null;
    };
    let scheduled = summary.auto_merge_request.is_some();
    let status = state.merge_status();
    let idle = state.writes.phase().is_none();
    let mut actions = status_action(state, chosen, bypass).into_iter();
    let action = actions.next().map(|action| {
        let (enabled, methods) = match &action {
            StatusAction::Merge(_, request) => (
                idle && request.is_some(),
                if scheduled {
                    Vec::new()
                } else {
                    state.merge_methods()
                },
            ),
            StatusAction::Lifecycle(_) => (idle, Vec::new()),
            StatusAction::Browser(..) => (true, Vec::new()),
        };
        let titles: Vec<_> = methods.into_iter().map(MergeMethod::title).collect();
        json!({
            "title":action.title(), "enabled":enabled, "idle":idle, "methods":titles,
            "method":state.merge_method(chosen).map(MergeMethod::title),
            "primary":matches!(action, StatusAction::Merge(..)),
            // It only opens a page of GitHub.
            "browser":matches!(action, StatusAction::Browser(..)),
        })
    });
    let second = actions
        .next()
        .map(|action| json!({"title":action.title(), "enabled":idle}));
    // The words of the reason that open the page of the conflicts.
    let link = (status == MergeStatus::Conflicts).then(|| {
        let url = state.link.canonical_url(Section::Conversation);
        json!({"words":"merge conflicts", "url":format!("{url}/conflicts")})
    });
    let (symbol, tint) = match status {
        MergeStatus::Ready => ("ready", "success"),
        MergeStatus::Blocked => ("blocked", "warning"),
        MergeStatus::Conflicts => ("conflicts", "danger"),
        MergeStatus::Draft => ("draft", "secondary"),
        MergeStatus::Merged => ("merged", "accent"),
        MergeStatus::Closed => ("closed", "danger"),
        MergeStatus::Unknown => ("unknown", "secondary"),
    };
    json!({
        "symbol":symbol, "tint":tint, "title":status.label(), "reason":reason(state, status),
        "action":action, "second":second, "link":link,
        "tiles":[checks_tile(state), comments_tile(state), approvals_tile(state)],
    })
}

#[cfg(test)]
mod tests;
