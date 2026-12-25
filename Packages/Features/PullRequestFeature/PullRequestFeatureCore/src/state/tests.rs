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
fn conversation_open_and_refresh_never_request_a_catalog_or_patch() {
    let mut state = open("");
    let requests = state.drain();
    assert_eq!(
        requests
            .iter()
            .map(|read| &read.resource)
            .collect::<Vec<_>>(),
        [
            &Resource::Summary,
            &Resource::Checks,
            &Resource::Activity,
            &Resource::Threads
        ]
    );
    run(requests, &mut state);
    let first = state.checks.rows.rows.len();
    assert!(first > 0);
    state.refresh();
    assert_eq!(state.checks.rows.rows.len(), first);
    assert_eq!(
        state
            .drain()
            .iter()
            .map(|read| &read.resource)
            .collect::<Vec<_>>(),
        [
            &Resource::Summary,
            &Resource::Checks,
            &Resource::Activity,
            &Resource::Threads
        ]
    );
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
fn checks_page_without_an_activity_or_file_read() {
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

#[test]
fn conversation_checks_fail_and_recover_with_only_explicit_retries() {
    let mut state = open("");
    for read in state.drain() {
        if read.resource == Resource::Checks {
            state.complete(read, Err(BackendFailure::Unavailable));
        } else {
            run(vec![read], &mut state);
        }
    }
    assert!(state.errors.contains_key(&Resource::Checks));
    state.select_section(Section::Checks);
    state.select_section(Section::Conversation);
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let first = find(&mut state, &Resource::Checks);
    run(vec![first], &mut state);
    let initial_count = state.checks.rows.rows.len();
    assert!(initial_count > 0);
    assert!(state.drain().is_empty());

    state.next(Resource::Checks);
    let page = find(&mut state, &Resource::Checks);
    assert_eq!(page.after.as_deref(), Some("checks-2"));
    state.complete(page, Err(BackendFailure::Unavailable));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.errors.contains_key(&Resource::Checks));
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let refresh = find(&mut state, &Resource::Checks);
    assert!(refresh.after.is_none());
    state.complete(refresh, Err(BackendFailure::Unavailable));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.drain().is_empty());

    state.refresh_checks();
    let retry = find(&mut state, &Resource::Checks);
    run(vec![retry], &mut state);
    assert!(!state.errors.contains_key(&Resource::Checks));
    assert_eq!(state.checks.rows.rows.len(), initial_count);
    assert!(state.drain().is_empty());
}

#[test]
fn checks_head_mismatch_retry_waits_for_current_summary() {
    for section in [Section::Conversation, Section::Checks] {
        let mut state = open("");
        let initial = state.drain();
        run(initial, &mut state);
        state.select_section(section);
        let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";

        state.refresh_checks();
        let mismatched = find(&mut state, &Resource::Checks);
        let mut checks = response(&mismatched);
        checks["headRefOid"] = json!(head);
        checks["actionsReference"]["head"] = json!(head);
        checks["checks"]["nodes"][0]["name"] = json!("New head check");
        state.complete(mismatched.clone(), Ok(checks.clone()));
        assert_ne!(state.checks.head.as_deref(), Some(head));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let summary = find(&mut state, &Resource::Summary);
        state.refresh_checks();
        state.next(Resource::Checks);
        state.complete(mismatched, Ok(checks.clone()));
        assert!(state.loading(&Resource::Checks));
        assert!(state.drain().is_empty());
        state.complete(summary.clone(), Err(BackendFailure::Unavailable));
        assert!(state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let retry = find(&mut state, &Resource::Summary);
        let mut fresh = response(&retry);
        fresh["headRefOid"] = json!(head);
        state.complete(summary, Ok(fresh.clone()));
        assert!(state.drain().is_empty());
        state.complete(retry, Ok(fresh));
        let first = find(&mut state, &Resource::Checks);
        assert!(first.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(first, Ok(checks));
        assert_eq!(state.checks.head.as_deref(), Some(head));
        assert_eq!(state.checks.rows.rows[0].name, "New head check");
        assert!(!state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());
    }
}

#[test]
fn checks_mismatch_during_toolbar_refresh_reuses_compatible_summary() {
    for inline_retry in [false, true] {
        let mut state = open("");
        let initial = state.drain();
        run(initial, &mut state);
        state.select_section(Section::Checks);
        state.refresh();
        let reads = state.drain();
        let [summary, checks] = reads.as_slice() else {
            panic!("expected Summary and Checks");
        };
        let mut fresh = response(summary);
        let mut page = response(checks);
        let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";
        fresh["headRefOid"] = json!(head);
        page["headRefOid"] = json!(head);
        let old_count = state.checks.rows.rows.len();

        state.complete(checks.clone(), Ok(page.clone()));
        assert_eq!(state.checks.rows.rows.len(), old_count);
        if inline_retry {
            state.refresh_checks();
        }
        assert!(state.drain().is_empty());
        state.complete(summary.clone(), Ok(fresh));
        let first = find(&mut state, &Resource::Checks);
        assert!(first.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(first, Err(BackendFailure::Unavailable));
        assert!(state.errors.contains_key(&Resource::Checks));
        assert!(state.drain().is_empty());

        state.refresh_checks();
        let retry = find(&mut state, &Resource::Checks);
        assert!(retry.after.is_none());
        assert!(state.drain().is_empty());
        state.complete(retry, Ok(page));
        assert_eq!(state.checks.head.as_deref(), Some(head));
        assert!(state.drain().is_empty());
    }
}

#[test]
fn checks_mismatch_during_toolbar_refresh_rejects_joined_old_summary() {
    let mut state = open("");
    let initial = state.drain();
    run(initial, &mut state);
    state.select_section(Section::Checks);
    state.refresh();
    let reads = state.drain();
    let [summary, checks] = reads.as_slice() else {
        panic!("expected Summary and Checks");
    };
    let mut page = response(checks);
    let head = "d7eaebdb9ec839e6afc56afe438b07cdc41350a5";
    page["headRefOid"] = json!(head);
    let old_count = state.checks.rows.rows.len();
    state.complete(checks.clone(), Ok(page.clone()));
    state.refresh_checks();
    assert!(state.drain().is_empty());
    state.complete(summary.clone(), Ok(response(summary)));
    assert!(state.drain().is_empty());
    assert!(state.errors.contains_key(&Resource::Checks));
    assert!(!state.loading(&Resource::Checks));
    assert_eq!(state.checks.rows.rows.len(), old_count);

    state.refresh_checks();
    let current = find(&mut state, &Resource::Summary);
    let mut fresh = response(&current);
    fresh["headRefOid"] = json!(head);
    state.complete(summary.clone(), Ok(fresh.clone()));
    assert!(state.loading(&Resource::Checks));
    assert!(state.drain().is_empty());
    state.complete(current, Ok(fresh));
    let first = find(&mut state, &Resource::Checks);
    assert!(first.after.is_none());
    assert!(state.drain().is_empty());
    state.complete(first, Ok(page));
    assert_eq!(state.checks.head.as_deref(), Some(head));
    assert!(!state.errors.contains_key(&Resource::Checks));
    assert!(state.drain().is_empty());
}
