use super::*;
use crate::fixture::response;
use crate::sidebar::Sidebar;

const PR: &str = "https://github.com/octo-labs/workbench/pull/42";
const DIGEST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn open(suffix: &str) -> State {
    State::new(Link::parse(&format!("{PR}{suffix}")).unwrap())
}

fn find(state: &mut State, resource: &Resource) -> Read {
    state
        .drain()
        .into_iter()
        .find(|read| &read.resource == resource)
        .unwrap()
}

fn run(reads: Vec<Read>, state: &mut State) {
    for read in reads {
        let reply = response(&read);
        state.complete(read, Ok(reply));
    }
}

fn next_batch(state: &mut State) {
    run(state.drain(), state);
}

fn digest(path: &str) -> Option<String> {
    (path == "README.md").then(|| DIGEST.to_owned())
}

#[test]
fn reused_files_window_resolves_file_then_comment_through_delayed_pages() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let link = Link::parse(&format!("{PR}/files?source=feed%2Fhome#diff-{DIGEST}R3")).unwrap();
    state.present(link);
    assert_eq!(state.resolve(digest), None);
    let read = find(&mut state, &Resource::Files);
    assert_eq!(read.after.as_deref(), Some("files-2"));
    run(vec![read], &mut state);
    assert_eq!(state.resolve(digest), None);
    let selection = state.selected.as_ref().unwrap();
    assert_eq!(selection.path, "README.md");
    assert_eq!(selection.lines.unwrap().first, 3);

    state.present(Link::parse(&format!("{PR}?source=feed%2Fhome#discussion_r9")).unwrap());
    assert_eq!(state.section, Section::Conversation);
    assert_eq!(state.resolve(digest), None);
    next_batch(&mut state);
    assert_eq!(state.resolve(digest), None);
    next_batch(&mut state);
    assert_eq!(state.resolve(digest), None);
    assert_eq!(state.comment_focus.as_deref(), Some("thread-reply"));
    assert!(state.drain().is_empty());
}

#[test]
fn unavailable_anchors_fall_back_once_with_original_path_query_and_fragment() {
    let suffix = format!("/files?source=feed%2Fhome#diff-{DIGEST}R9999");
    let mut state = open(&suffix);
    next_batch(&mut state);
    assert_eq!(state.resolve(digest), None);
    next_batch(&mut state);
    assert_eq!(state.resolve(digest), None);
    next_batch(&mut state);
    assert_eq!(state.resolve(digest), Some(format!("{PR}{suffix}")));
    assert_eq!(state.resolve(digest), None);
}

#[test]
fn filtering_a_loaded_catalog_preserves_file_state_and_delayed_permalink_reads() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let viewed = state
        .files
        .rows
        .iter()
        .find(|file| file.viewer_viewed_state == "VIEWED")
        .unwrap();
    let viewed_path = viewed.path.clone();
    state.focus_file(viewed_path.clone());
    assert!(
        state.is_collapsed(
            state
                .files
                .rows
                .iter()
                .find(|file| file.path == viewed_path)
                .unwrap()
        )
    );
    state.toggle_file("Sources/Branches.swift");
    let original_selection = state.selected.as_ref().unwrap().path.clone();
    let original_disclosure = state.collapsed.clone();
    let navigation = state.navigation;
    state.drain();

    let mut sidebar = Sidebar::default();
    sidebar.refresh(&state.files.rows, state.file_data_epoch, str::cmp);
    sidebar.filter(Some("swift"));
    sidebar.search("DOES NOT MATCH".into());
    sidebar.refresh(&state.files.rows, state.file_data_epoch, str::cmp);
    assert!(sidebar.paths.is_empty());
    assert_eq!(sidebar.viewed, 1);
    assert_eq!(state.selected.as_ref().unwrap().path, original_selection);
    assert_eq!(state.collapsed, original_disclosure);
    assert_eq!(state.navigation, navigation);
    assert!(state.drain().is_empty());

    let suffix = format!("/files?source=feed%2Fhome#diff-{DIGEST}R3");
    state.present(Link::parse(&format!("{PR}{suffix}")).unwrap());
    assert_eq!(state.resolve(digest), None);
    let read = find(&mut state, &Resource::Files);
    assert_eq!(read.after.as_deref(), Some("files-2"));
    run(vec![read], &mut state);
    assert_eq!(state.resolve(digest), None);
    let selected = state.selected.as_ref().unwrap();
    assert_eq!(selected.path, "README.md");
    assert_eq!(selected.lines.unwrap().first, 3);
    sidebar.reveal_link(&selected.path);
    sidebar.refresh(&state.files.rows, state.file_data_epoch, str::cmp);
    assert!(sidebar.paths.contains(&viewed_path));
    assert!(sidebar.paths.contains(&selected.path));
    assert_eq!(state.link.original, format!("{PR}{suffix}"));
}

#[test]
fn failed_refresh_keeps_the_complete_loaded_prefix_and_ignores_superseded_reads() {
    let mut state = open("");
    next_batch(&mut state);
    state.next(Resource::Activity);
    next_batch(&mut state);
    assert_eq!(state.activity.rows.len(), 3);

    state.refresh();
    let old = find(&mut state, &Resource::Activity);
    state.refresh();
    let current = find(&mut state, &Resource::Activity);
    run(vec![old], &mut state);
    assert!(state.drain().is_empty());
    assert!(state.loading(&Resource::Activity));
    run(vec![current], &mut state);
    assert_eq!(state.activity.rows.len(), 3);
    let second = find(&mut state, &Resource::Activity);
    assert_eq!(second.after.as_deref(), Some("activity-2"));
    state.complete(second, Err(BackendFailure::Unavailable));
    assert_eq!(state.activity.rows.len(), 3);
    assert_eq!(state.activity.paging.next, None);
    assert!(state.errors.contains_key(&Resource::Activity));
}

#[test]
fn failed_patch_stops_until_retried() {
    let mut state = open("/files");
    next_batch(&mut state);
    let old_patch = find(&mut state, &Resource::Patch);
    state.complete(old_patch.clone(), Err(BackendFailure::Unavailable));
    let files_count = state.files.rows.len();
    assert_eq!(
        state.errors[&Resource::Patch],
        "The diff could not be loaded."
    );
    state.load_selected_patch();
    assert!(state.drain().is_empty());

    state.retry_patch();
    let retry = find(&mut state, &Resource::Patch);
    assert_eq!(retry.offset, 0);
    assert_ne!(retry.ticket, old_patch.ticket);
    assert_ne!(
        retry.patch.as_ref().unwrap().id,
        old_patch.patch.as_ref().unwrap().id
    );
    state.complete(old_patch.clone(), Ok(response(&old_patch)));
    assert!(state.loading(&Resource::Patch));
    state.complete(retry.clone(), Ok(response(&retry)));
    assert_eq!(state.files.rows.len(), files_count);
    assert!(!state.patches.is_empty());
    assert!(!state.errors.contains_key(&Resource::Patch));
}

#[test]
fn refreshing_files_can_retry_a_failed_patch() {
    let mut state = open("/files");
    next_batch(&mut state);
    let patch = find(&mut state, &Resource::Patch);
    state.complete(patch, Err(BackendFailure::Unavailable));

    state.refresh();
    assert!(!state.errors.contains_key(&Resource::Patch));
    next_batch(&mut state);
    assert!(state.loading(&Resource::Patch));
}

#[test]
fn changed_base_retires_patch_coordinates_and_rejects_late_chunk() {
    let mut state = open("/files");
    next_batch(&mut state);
    let old_patch = find(&mut state, &Resource::Patch);
    let old_document = state.file_document;
    state.refresh();
    let summary = find(&mut state, &Resource::Summary);
    let mut value = response(&summary);
    value["baseRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
    state.complete(summary, Ok(value));
    assert!(state.file_document > old_document);
    assert!(state.selected.is_none());
    assert!(state.files.rows.is_empty());
    run(vec![old_patch], &mut state);
    assert!(state.patches.is_empty());
}

#[test]
fn checks_initial_reads_exclude_activity_and_catalog() {
    let mut state = open("/checks");
    let requests = state.drain();
    assert_eq!(
        requests
            .iter()
            .map(|read| &read.resource)
            .collect::<Vec<_>>(),
        [&Resource::Summary, &Resource::Checks]
    );
    run(requests, &mut state);
    state.next(Resource::Checks);
    let next = find(&mut state, &Resource::Checks);
    assert_eq!(next.after.as_deref(), Some("checks-2"));
    run(vec![next], &mut state);
    assert_eq!(state.checks.rows.rows.len(), 6);
    assert!(state.checks.rows.paging.next.is_none());
    assert!(state.drain().is_empty());
}

#[test]
fn a_changed_diff_keeps_the_line_draft_but_rejects_its_old_coordinates() {
    use crate::review::{Selection, Side, Target};

    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let revision = state.review_revision().unwrap();
    let selection = Selection {
        path: "Sources/Branches.swift".into(),
        start: 2,
        end: 3,
        start_side: Side::Right,
        end_side: Side::Right,
    };
    let target = Target::Line {
        selection,
        revision,
    };
    state.writes.open(target.clone());
    state.writes.edit_body("Fixture draft".into());
    assert!(state.can_submit_review_draft());
    state.refresh();
    let summary = find(&mut state, &Resource::Summary);
    let mut value = response(&summary);
    value["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
    state.complete(summary, Ok(value));
    assert_eq!(state.writes.body(&target), "Fixture draft");
    assert!(state.submit_review_draft().is_none());
}

#[test]
fn a_reply_receipt_retires_older_reads_and_keeps_reply_paging_usable() {
    use crate::review::Target;

    let mut state = open("");
    next_batch(&mut state);
    next_batch(&mut state);
    let thread = "thread-3".to_owned();
    state.writes.open(Target::Reply(thread.clone()));
    state.writes.edit_body("Fixture acknowledgement".into());
    let attempt = state.submit_review_draft().unwrap();
    let replies = Resource::Replies(thread.clone());
    state.replies.get_mut(&thread).unwrap().begin_refresh();
    state.restart(replies.clone());
    state.threads.begin_refresh();
    state.restart(Resource::Threads);
    let stale = state.drain();
    assert_eq!(stale.len(), 2);
    let outcome = attempt
        .outcome(json!({
            "id":"confirmed-reply","body":"Fixture acknowledgement","createdAt":819_999_000.0,
            "url":"https://github.com/octo-labs/workbench/pull/42#discussion_r42"
        }))
        .unwrap();
    state.apply_review_receipt(&attempt, outcome);
    run(stale, &mut state);
    assert!(state.replies[&thread].refresh.is_none());
    assert!(state.threads.refresh.is_none());
    state.next(replies.clone());
    let next = find(&mut state, &replies);
    assert_eq!(next.after.as_deref(), Some("reply-2"));
    run(vec![next], &mut state);
    assert_eq!(
        state.replies[&thread]
            .rows
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["thread-root", "thread-reply", "confirmed-reply"]
    );
}

mod changes;
mod checks_recovery;
mod comments;
mod discuss;
mod ended;
mod merge;
mod reactions;
mod refresh;

#[test]
fn signed_activity_rows_load_alongside_summary_threads_and_checks() {
    let mut state = open("");
    next_batch(&mut state);
    assert!(state.errors.is_empty());
    assert!(state.summary.is_some());
    assert!(!state.threads.rows.is_empty());
    assert!(!state.checks.rows.rows.is_empty());
    assert!(
        state
            .activity
            .rows
            .iter()
            .any(|row| row.kind == "IssueComment")
    );
    assert!(
        state
            .activity
            .rows
            .iter()
            .any(|row| row.kind == "PullRequestReview")
    );
    state.next(Resource::Activity);
    next_batch(&mut state);
    assert_eq!(state.activity.rows.len(), 3);
    assert!(state.errors.is_empty());
}

#[test]
fn malformed_activity_refresh_keeps_loaded_content_and_can_retry() {
    let mut state = open("");
    next_batch(&mut state);
    state.next(Resource::Activity);
    next_batch(&mut state);
    state.refresh();
    for read in state.drain() {
        let mut reply = response(&read);
        if read.resource == Resource::Activity {
            reply["nodes"][0]["__typename"] = json!(null);
        }
        state.complete(read, Ok(reply));
    }

    assert_eq!(state.activity.rows.len(), 3);
    assert!(state.summary.is_some());
    assert!(!state.threads.rows.is_empty());
    assert!(!state.checks.rows.rows.is_empty());
    assert_eq!(state.errors.len(), 1);
    assert_eq!(
        state.errors[&Resource::Activity],
        "Pull request activity could not be read."
    );
    state.next(Resource::Activity);
    next_batch(&mut state);
    next_batch(&mut state);
    assert_eq!(state.activity.rows.len(), 3);
    assert!(state.errors.is_empty());
}

#[test]
fn malformed_summary_still_reports_the_pull_request_error() {
    let mut state = open("");
    let summary = find(&mut state, &Resource::Summary);
    state.complete(summary, Ok(json!({})));
    assert!(state.summary.is_none());
    assert_eq!(
        state.errors[&Resource::Summary],
        "The pull request response could not be read."
    );
}

#[test]
fn malformed_initial_activity_does_not_hide_independent_reads() {
    let mut state = open("");
    for read in state.drain() {
        let reply = if read.resource == Resource::Activity {
            json!({})
        } else {
            response(&read)
        };
        state.complete(read, Ok(reply));
    }

    assert!(state.activity.rows.is_empty());
    assert!(state.summary.is_some());
    assert!(!state.threads.rows.is_empty());
    assert!(!state.checks.rows.rows.is_empty());
    assert_eq!(state.errors.len(), 1);
    assert_eq!(
        state.errors[&Resource::Activity],
        "Pull request activity could not be read."
    );
    state.next(Resource::Activity);
    next_batch(&mut state);
    assert!(!state.activity.rows.is_empty());
    assert!(state.errors.is_empty());
}

#[test]
fn viewed_uses_issued_page_and_changes_only_after_readback() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    state.next(Resource::Files);
    next_batch(&mut state);
    let path = "README.md";
    state.expanded.insert(path.into());
    let collapsed = |state: &State| {
        state.is_collapsed(
            state
                .files
                .rows
                .iter()
                .find(|file| file.path == path)
                .unwrap(),
        )
    };
    assert!(!collapsed(&state));

    let Some(ViewedRequest::Write(write)) = state.begin_file_viewed(path) else {
        panic!("expected a viewed mutation");
    };
    assert_eq!(write.after.as_deref(), Some("files-2"));
    assert!(write.desired);
    assert!(state.begin_file_viewed(path).is_none());
    state.finish_file_viewed(&write, None);
    assert!(!collapsed(&state));
    let Some(ViewedRequest::Check(check)) = state.begin_file_viewed(path) else {
        panic!("ambiguous write must retry the read only");
    };
    state.finish_file_viewed(&write, Some(true));
    assert!(!collapsed(&state));
    state.finish_file_viewed(&check, Some(true));
    assert!(collapsed(&state));

    let Some(ViewedRequest::Write(unmark)) = state.begin_file_viewed(path) else {
        panic!("expected an unviewed mutation");
    };
    assert!(!unmark.desired);
    state.finish_file_viewed(&unmark, Some(false));
    assert!(!collapsed(&state));

    let Some(ViewedRequest::Write(stale)) = state.begin_file_viewed(path) else {
        panic!("expected a viewed mutation");
    };
    state.reset_files();
    state.finish_file_viewed(&stale, Some(true));
    assert!(state.viewed_statuses().is_empty());
}

mod files_prefetch;
mod metadata;
mod viewed;

/// The screen reader hears a first load, and not a refresh of the rows that are already shown.
#[test]
fn a_refresh_of_shown_checks_is_told_apart_from_the_first_load() {
    let mut state = open("/checks");
    let first = state.drain();
    assert!(state.loading(&Resource::Checks) && !state.has_data(&Resource::Checks));
    run(first, &mut state);
    assert!(state.has_data(&Resource::Checks));
    state.refresh_checks();
    assert!(!state.drain().is_empty());
    assert!(state.loading(&Resource::Checks) && state.has_data(&Resource::Checks));
}

#[test]
fn the_start_file_is_selected_for_its_diff_until_someone_chooses() {
    let mut state = open("/files");
    next_batch(&mut state);
    next_batch(&mut state);
    let paths: Vec<_> = (state.files.rows.iter())
        .map(|file| file.path.clone())
        .collect();
    let selected = |state: &State| state.selected.as_ref().unwrap().path.clone();
    assert_eq!(selected(&state), paths[0]);
    state.start_at(&paths[1]);
    assert_eq!((selected(&state), state.navigation), (paths[1].clone(), 0));
    state.focus_file(paths[0].clone());
    state.start_at(&paths[1]);
    assert_eq!(selected(&state), paths[0], "a choice wins");
}
