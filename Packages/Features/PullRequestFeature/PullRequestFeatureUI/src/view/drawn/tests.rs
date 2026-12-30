//! The viewer on a system without a document renderer.
use super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::native_diff::tests::{answer, test_commands},
};
use gh_design_system::{GpuiControls, TextFieldPort};
use gh_presentation::{Link, Section};
use gpui::{TestAppContext, px, size};

#[gpui::test]
fn every_section_draws_without_the_native_services(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let focus = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        let [focus, document, footer] = focus;
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    for section in [
        Section::Conversation,
        Section::Comments,
        Section::Checks,
        Section::Files,
    ] {
        viewer.update(cx, |viewer, cx| {
            viewer.state.select_section(section);
            answer(&mut viewer.state, "h1", None);
            cx.notify();
        });
        cx.run_until_parked();
    }
    viewer.read_with(cx, |viewer, _| {
        let ids: Vec<_> = viewer
            .sources()
            .into_iter()
            .map(|source| source.id)
            .collect();
        // The description, then the newest first.
        assert_eq!(ids, ["head", "summary", "issue-99", "review-7", "issue-1"]);
        assert!(viewer.conversation_view.is_some());
        assert!(viewer.conversation_sent.is_none(), "no document was sent");
    });
}

/// The names of all that the four sections draw.
fn drawn_names(host: crate::host::NativeHost, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: host,
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, host)
    });
    cx.simulate_resize(size(px(1180.), px(2000.)));
    cx.simulate_accessibility_activation();
    let mut names = String::new();
    for section in [
        Section::Conversation,
        Section::Comments,
        Section::Checks,
        Section::Files,
    ] {
        viewer.update(cx, |viewer, cx| {
            viewer.state.select_section(section);
            answer(&mut viewer.state, "h1", None);
            cx.notify();
        });
        cx.run_until_parked();
        names += &cx.update(|window, _| window.debug_a11y_tree_json().unwrap_or_default());
    }
    names
}

/// The changes that need a sheet or another native piece.
const LATER: [&str; 4] = ["Edit ", "Review…", "Reply", "New comment"];
/// The changes of one press.
const NOW: [&str; 2] = ["Resolve", "Mark as "];

#[gpui::test]
fn the_drawn_viewer_offers_only_the_changes_of_one_press(cx: &mut TestAppContext) {
    let names = drawn_names(drawn_host(), cx);
    for write in LATER {
        assert!(!names.contains(write), "{write}: {names}");
    }
    for write in NOW.into_iter().chain(["Open in GitHub"]) {
        assert!(names.contains(write), "{write}: {names}");
    }
}

/// The test above can find a write control, when there is one.
#[gpui::test]
fn a_host_that_writes_offers_writes(cx: &mut TestAppContext) {
    let host = crate::host::NativeHost {
        writes: crate::host::Writes::ALL,
        ..drawn_host()
    };
    let names = drawn_names(host, cx);
    for write in LATER.into_iter().chain(NOW) {
        assert!(names.contains(write), "{write}: {names}");
    }
}

#[gpui::test]
fn a_failed_read_is_a_named_status(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    state
        .errors
        .insert(Resource::Summary, "GitHub did not answer.".into());
    state
        .errors
        .insert(Resource::Activity, "GitHub did not answer.".into());
    state
        .errors
        .insert(Resource::Threads, "The rate limit is reached.".into());
    let (_, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert_eq!(tree.matches("GitHub did not answer.").count(), 1);
    assert_eq!(tree.matches("The rate limit is reached.").count(), 1);
    assert!(tree.contains("Try again"));
}

#[gpui::test]
fn a_reviewer_read_without_its_scope_says_so(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    state.errors.insert(
        Resource::ReviewRequests,
        "GitHub CLI cannot read teams.".into(),
    );
    let (_, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("GitHub CLI cannot read teams."));
}

#[gpui::test]
fn a_failed_first_read_offers_only_to_try_again(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    for resource in [Resource::Activity, Resource::Threads] {
        state
            .errors
            .insert(resource, "Could not reach GitHub.".into());
    }
    let (_, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Try again"));
    assert!(!tree.contains("Load activity") && !tree.contains("Load threads"));
}

#[gpui::test]
fn a_thread_is_drawn_at_its_line_and_in_comments(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap();
    let mut state = State::new(link);
    let patch = (
        "Sources/Branches.swift",
        "@@ -1,3 +1,3 @@\n a\n b\n c".into(),
    );
    answer(&mut state, "h1", Some(&[patch]));
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(1000.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Comment on new line 2"), "{tree}");
    assert!(
        tree.contains("branch name in the cached snapshot"),
        "{tree}"
    );
    assert!(tree.contains("Load more replies"), "{tree}");

    viewer.update(cx, |viewer, cx| {
        viewer.state.select_section(Section::Comments);
        answer(&mut viewer.state, "h1", None);
        cx.notify();
    });
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(
        tree.contains("branch name in the cached snapshot"),
        "{tree}"
    );
}

const MERGE_WRITES: [&str; 5] = [
    "Squash and merge",
    "Ready for review",
    "Convert to draft",
    "Close pull request",
    "Reopen",
];

/// The tree of the Merge status section for each state, for a person who may change it.
fn merge_cards(host: crate::host::NativeHost, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: host,
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_can_close = Some(true);
    summary.viewer_can_reopen = Some(true);
    summary.repository = Some(
        serde_json::from_value(serde_json::json!({
            "viewerPermission": "WRITE", "squashMergeAllowed": true,
            "mergeCommitAllowed": false, "rebaseMergeAllowed": false,
            "autoMergeAllowed": false,
        }))
        .unwrap(),
    );
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, host)
    });
    cx.simulate_resize(size(px(1180.), px(2000.)));
    cx.simulate_accessibility_activation();
    let states = [
        ("OPEN", "MERGEABLE", "CLEAN", false, "Able to merge"),
        ("OPEN", "MERGEABLE", "BLOCKED", false, "Merging is blocked"),
        ("OPEN", "CONFLICTING", "DIRTY", false, "Merge conflicts"),
        ("OPEN", "MERGEABLE", "DRAFT", true, "Draft"),
        ("OPEN", "UNKNOWN", "UNKNOWN", false, "Checking merge status"),
        ("MERGED", "UNKNOWN", "UNKNOWN", false, "Merged"),
        ("CLOSED", "UNKNOWN", "UNKNOWN", false, "Closed"),
    ];
    states
        .map(|(pr, mergeable, merge_state, draft, label)| {
            viewer.update(cx, |viewer, cx| {
                let summary = viewer.state.summary.as_mut().unwrap();
                summary.state = pr.into();
                summary.mergeable = mergeable.into();
                summary.merge_state_status = Some(merge_state.into());
                summary.is_draft = draft;
                viewer.state.select_section(Section::Merge);
                cx.notify();
            });
            cx.run_until_parked();
            let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
            assert!(tree.contains(&format!("Merge status: {label}")), "{tree}");
            tree
        })
        .into()
}

#[gpui::test]
fn each_state_of_the_drawn_merge_card_offers_no_write(cx: &mut TestAppContext) {
    for tree in merge_cards(drawn_host(), cx) {
        for write in MERGE_WRITES {
            assert!(!tree.contains(write), "{write}: {tree}");
        }
    }
}

/// The test above can find each of the writes, when there is one.
#[gpui::test]
fn a_merge_card_that_writes_offers_them(cx: &mut TestAppContext) {
    let host = crate::host::NativeHost {
        writes: crate::host::Writes::ALL,
        ..drawn_host()
    };
    let trees = merge_cards(host, cx).concat();
    for write in MERGE_WRITES {
        assert!(trees.contains(write), "{write}");
    }
}

#[gpui::test]
fn the_timeline_draws_its_events_and_follows_the_filter(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let events = [
        serde_json::json!({"id":"0123456789abcdef","__typename":"PullRequestCommit",
            "body":"Cache the lookups","createdAt":1.0,"url":"https://github.com/octo-labs/workbench/commit/0123456"}),
        serde_json::json!({"id":"pushed","__typename":"HeadRefForcePushedEvent","body":"","createdAt":2.0,
            "before":"aaaaaaaaaa","after":"bbbbbbbbbb",
            "author":{"login":"pusher","url":"https://github.com/pusher"}}),
    ];
    for event in events {
        let row = serde_json::from_value(event).unwrap();
        state.activity.rows.push(row);
    }
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    viewer.update(cx, |viewer, _| {
        let sources = viewer.sources();
        let [pushed, commit] = [&sources[2], &sources[3]];
        assert!(
            pushed
                .markdown
                .starts_with("pusher force-pushed the head branch from aaaaaaa to bbbbbbb · "),
            "{}",
            pushed.markdown
        );
        assert!(commit.markdown.starts_with("Cache the lookups · "));
        assert!(
            commit.markdown.ends_with(" · 0123456"),
            "{}",
            commit.markdown
        );
        for source in [pushed, commit] {
            let event = source.event.as_ref().unwrap();
            let [(range, url)] = &event.links[..] else {
                panic!("one link: {}", source.markdown);
            };
            assert!(url.starts_with("https://github.com/"));
            assert!(["pusher", "Cache the lookups"].contains(&&source.markdown[range.clone()]));
        }

        viewer
            .state
            .set_activity_filter(Some(crate::activity::ActivityFilter::Commits));
        let ids: Vec<_> = viewer
            .sources()
            .into_iter()
            .map(|source| source.id)
            .collect();
        assert_eq!(ids, ["head", "summary", "0123456789abcdef"]);
    });
}

thread_local! {
    static ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[gpui::test]
fn each_picture_of_the_drawn_views_is_asked_once(cx: &mut TestAppContext) {
    let host = crate::host::NativeHost {
        load_avatar: |_, address| ASKED.with_borrow_mut(|asked| asked.push(address.into())),
        ..drawn_host()
    };
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: host,
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let actor = |name: &str| {
        serde_json::from_value(serde_json::json!({"login":name,"url":null,"avatarUrl":name}))
            .unwrap()
    };
    state.summary.as_mut().unwrap().author = Some(actor("author"));
    for row in &mut state.activity.rows {
        row.author = Some(actor("writer"));
    }
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, host)
    });
    cx.run_until_parked();
    viewer.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let asked = ASKED.take();
    for name in ["author", "writer"] {
        assert_eq!(asked.iter().filter(|a| *a == name).count(), 1, "{asked:?}");
    }
    viewer.update(cx, |viewer, _| {
        let sources = viewer.sources();
        assert_eq!(sources[1].avatar.as_deref(), Some("author"));
        viewer.set_avatar("author".into(), vec![1]);
        assert!(viewer.avatars.borrow()["author"].is_some());
    });
}

#[gpui::test]
fn the_drawn_tree_filters_by_text_and_by_extension(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gh_design_system::bind_text_field_keys(cx);
        cx.set_global(Commands {
            native_host: drawn_host(),
            // As the app does: the field reports after the platform event.
            mount_text_field: |model, edited, window, cx| {
                let (edited, app) = (std::rc::Rc::new(edited), cx.to_async());
                let edited = Box::new(move |value: String| {
                    let edited = edited.clone();
                    app.update(|cx| edited(value, cx));
                });
                GpuiControls.mount_text_field(model, edited, window, cx)
            },
            handle: |_, cx| cx.windows()[0].downcast(),
            ..test_commands()
        });
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    state.select_section(Section::Files);
    answer(&mut state, "h1", None);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap_or_default());
    assert!(tree.contains("File filters") && tree.contains("Filter files by name or path"));
    let shown = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        viewer.read_with(cx, |viewer, _| viewer.sidebar.paths.len())
    };
    let all = shown(cx);
    assert!(all > 0);
    let field = viewer.read_with(cx, |viewer, _| {
        viewer
            .file_filter
            .as_ref()
            .map(|filter| filter.field.focus_handle())
    });
    cx.update(|window, cx| window.focus(&field.expect("the footer has a field"), cx));
    cx.run_until_parked();
    cx.simulate_input("no such file");
    assert_eq!(shown(cx), 0, "typing filters the tree");
    // A link that clears the query also empties the field.
    viewer.update(cx, |viewer, cx| {
        viewer.sidebar.search(String::new());
        viewer.sidebar.filter(Some("nothing"));
        cx.notify();
    });
    assert_eq!(shown(cx), all);
}

#[gpui::test]
fn the_drawn_viewer_says_when_it_refreshes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", Some(&[]));
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_accessibility_activation();
    let spoken = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.debug_a11y_tree_json().unwrap_or_default())
    };
    viewer.update(cx, |viewer, cx| {
        viewer.refresh();
        cx.notify();
    });
    assert!(spoken(cx).contains("Refreshing the pull request"));
    viewer.update(cx, |viewer, cx| {
        answer(&mut viewer.state, "h1", Some(&[]));
        cx.notify();
    });
    // The outcome: "Pull request refreshed", or that some of it was not.
    assert!(spoken(cx).contains("refreshed"));
}
