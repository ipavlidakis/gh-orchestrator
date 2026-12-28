use super::*;
use crate::state::{CommentFilter, CommentOptions};

fn thread(id: &str, path: &str, line: Option<u32>, comments: &[(&str, bool, f64)]) -> Value {
    let comments = comments
        .iter()
        .enumerate()
        .map(|(index, (author, mine, time))| {
            json!({"id":format!("{id}-{index}"),"body":"Text","createdAt":time,
                "author":{"login":author},"viewerDidAuthor":mine,"url":format!("{PR}#discussion_r1")})
        })
        .collect();
    json!({"id":id,"path":path,"line":line,"isResolved":false,"isOutdated":false,
        "diffSide":"LEFT","viewerCanReply":true,"viewerCanResolve":true,
        "comments":crate::fixture::page(comments, None)})
}

fn loaded() -> State {
    let mut state = open("");
    state.drain();
    state.active.clear();
    state.select_section(Section::Comments);
    let read = find(&mut state, &Resource::Threads);
    let mut resolved = thread(
        "resolved",
        "a.rs",
        Some(9),
        &[("sam", false, 1.), ("me", true, 9.)],
    );
    resolved["isResolved"] = json!(true);
    let mut outdated = thread("outdated", "b.rs", None, &[("me", true, 3.)]);
    outdated["isOutdated"] = json!(true);
    let page = crate::fixture::page(
        vec![
            outdated,
            resolved,
            thread("open", "a.rs", Some(2), &[("sam", false, 5.)]),
        ],
        None,
    );
    state.complete(read, Ok(page));
    state
}

fn ids(state: &State, options: CommentOptions) -> Vec<&str> {
    let rows = state.listed_threads(&options);
    rows.iter().map(|row| row.thread.id.as_str()).collect()
}

#[test]
fn segments_and_options_filter_the_loaded_threads() {
    let state = loaded();
    let options = |filter| CommentOptions {
        filter,
        ..Default::default()
    };
    assert_eq!(
        ids(&state, options(CommentFilter::All)),
        ["open", "resolved", "outdated"]
    );
    assert_eq!(ids(&state, CommentOptions::default()), ["open", "outdated"]);
    // A reply makes a thread the viewer's own.
    assert_eq!(
        ids(&state, options(CommentFilter::Mine)),
        ["resolved", "outdated"]
    );
    let mut narrowed = options(CommentFilter::All);
    narrowed.newest_first = true;
    assert_eq!(
        ids(&state, narrowed.clone()),
        ["resolved", "open", "outdated"]
    );
    narrowed.hide_outdated = true;
    assert_eq!(ids(&state, narrowed.clone()), ["resolved", "open"]);
    narrowed.author = Some("me".into());
    assert!(ids(&state, narrowed).is_empty());
    assert_eq!(state.comment_authors(), ["me", "sam"].into());
}

#[test]
fn a_thread_opens_at_its_current_line() {
    let state = loaded();
    let digest = |_: &str| Some(DIGEST.to_owned());
    assert_eq!(
        state.thread_url("open", digest),
        Some(format!("{PR}/files#diff-{DIGEST}L2"))
    );
    assert_eq!(
        state.thread_url("outdated", digest),
        Some(format!("{PR}/files#diff-{DIGEST}"))
    );
    assert_eq!(state.thread_url("missing", digest), None);
}

#[test]
fn threads_can_be_resolved_from_comments() {
    let mut state = loaded();
    assert!(state.resolve_thread("open".into()).is_some());
}

#[test]
fn a_thread_without_loaded_comments_stays_listed_like_the_tab_count() {
    let mut state = loaded();
    state.refresh();
    let read = find(&mut state, &Resource::Threads);
    let page = crate::fixture::page(
        vec![
            thread("hidden", "a.rs", Some(1), &[]),
            thread("open", "a.rs", Some(2), &[("sam", false, 5.)]),
        ],
        None,
    );
    state.complete(read, Ok(page));
    let rows = state.listed_threads(&CommentOptions::default());
    assert_eq!(rows.len(), state.threads.rows.len());
    assert!(rows[0].first.is_none() && rows[0].replies == 0);
    assert_eq!(state.comment_authors(), ["sam"].into());
}
