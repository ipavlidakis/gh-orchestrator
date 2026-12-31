//! The header: its texts, its Tab order, and what its buttons and tiles do.

use super::{super::head::Head, *};
use pull_request_feature_core::document::Subtitle;
use serde_json::json;

fn head() -> Source {
    let tile = |title: &str, section: Option<&str>| {
        json!({"title":title,"section":section,"text":"2 successful","detail":"2 successful",
            "note":null,"segments":[{"count":2,"tint":"success"}],"more":false,"rest":"secondary"})
    };
    Source {
        id: "head".into(),
        head: Some(Head {
            rename: false,
            title: "Cache the lookups".into(),
            number: 42,
            line: Subtitle {
                state: "DRAFT".into(),
                actor: None,
                words: "wants to merge 2 commits".into(),
                time: None,
            },
            base: ("main".into(), "https://e.test/tree/main".into()),
            head: ("fix/cache".into(), "https://e.test/tree/fix/cache".into()),
            status: json!({"symbol":"draft","tint":"secondary","title":"Draft",
                "reason":"Draft pull requests cannot be merged.",
                "tiles":[tile("Checks", Some("checks")), tile("Approvals", None)]}),
        }),
        ..Default::default()
    }
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

#[gpui::test]
fn the_header_selects_copies_and_takes_tab_in_reading_order(cx: &mut TestAppContext) {
    let (view, opened, cx) = open("<p>x</p>", cx);
    view.update(cx, |view, cx| view.set_sources(&[head()], cx));
    cx.run_until_parked();
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    cx.dispatch_action(SelectAll);
    cx.dispatch_action(Copy);
    assert_eq!(
        clipboard(cx).unwrap(),
        "Cache the lookups #42\nwants to merge 2 commits into main from fix/cache\n\n\
         Draft\nDraft pull requests cannot be merged.\nChecks 2 successful\nApprovals 2 successful"
    );
    // Base, its button, head, its button, then the tile that opens a section.
    let mut copied = Vec::new();
    for _ in 0..5 {
        cx.dispatch_action(Tab);
        cx.dispatch_action(Press);
        copied.push(clipboard(cx).unwrap());
    }
    assert_eq!(
        (copied[1].as_str(), copied[3].as_str()),
        ("main", "fix/cache")
    );
    assert_eq!(
        *opened.borrow(),
        [
            "browser:https://e.test/tree/main",
            "browser:https://e.test/tree/fix/cache",
            "section:checks"
        ]
    );
    cx.dispatch_action(Tab);
    view.read_with(cx, |view, _| assert_eq!(view.keyboard, None));
}

#[gpui::test]
fn a_comment_cannot_copy_or_change_the_section(cx: &mut TestAppContext) {
    let (view, opened, cx) = open(
        "<p><a href=\"copy:x\">one</a> <a href=\"section:files\">two</a></p>",
        cx,
    );
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    // Also an address that got past the parser stays a link that does nothing.
    for _ in 0..3 {
        cx.dispatch_action(Tab);
        cx.dispatch_action(Press);
    }
    view.update(cx, |view, cx| {
        view.follow(0, "copy:x", cx);
        view.follow(0, "section:files", cx);
    });
    cx.run_until_parked();
    assert_eq!(clipboard(cx), None);
    assert!(opened.borrow().is_empty());
}

#[gpui::test]
fn the_action_of_the_status_card_is_a_button(cx: &mut TestAppContext) {
    let (view, opened, cx) = open("<p>x</p>", cx);
    let with = |action: serde_json::Value| {
        let mut source = head();
        if let Some(head) = &mut source.head {
            head.status["action"] = action;
        }
        source
    };
    let stops = |cx: &mut VisualTestContext, action| {
        view.update(cx, |view, cx| view.set_sources(&[with(action)], cx));
        view.read_with(cx, |view, _| view.stops())
    };
    let without = stops(cx, serde_json::Value::Null).len();
    // One method needs no menu. Two have a second stop.
    let one = json!({"title":"Squash and merge","enabled":true,"methods":["Squash and merge"]});
    assert_eq!(stops(cx, one).len(), without + 1);
    let two = json!({"title":"Squash and merge","enabled":true,"methods":["A","B"]});
    let stops = stops(cx, two);
    assert_eq!(stops.len(), without + 2);
    let button = stops
        .into_iter()
        .find(|&(card, text, link)| {
            view.read_with(cx, |view, _| {
                view.url((card, text, link))
                    .is_some_and(|url| url == "action:Squash and merge")
            })
        })
        .expect("the button is a Tab stop");
    view.update(cx, |view, cx| {
        view.follow(button.0, "action:Squash and merge", cx)
    });
    cx.run_until_parked();
    assert_eq!(opened.borrow().as_slice(), ["action:Squash and merge"]);
}

#[gpui::test]
fn the_conflicts_link_and_both_buttons_take_tab_in_order(cx: &mut TestAppContext) {
    let (view, opened, cx) = open("<p>x</p>", cx);
    let page = "https://e.test/pull/42/conflicts";
    let mut source = head();
    if let Some(head) = &mut source.head {
        head.status["reason"] = "Resolve the merge conflicts before this can merge.".into();
        head.status["link"] = json!({"words":"merge conflicts", "url":page});
        head.status["action"] = json!({"title":"Resolve conflicts","enabled":true});
        head.status["second"] = json!({"title":"Ready for review","enabled":true});
    }
    view.update(cx, |view, cx| view.set_sources(&[source], cx));
    let stops = view.read_with(cx, |view, _| {
        let urls = view.stops().into_iter().filter_map(|stop| view.url(stop));
        urls.map(|url| url.to_string()).collect::<Vec<_>>()
    });
    let at = stops.iter().position(|url| url == page).expect("the link");
    assert_eq!(
        stops[at + 1..at + 3],
        ["action:Resolve conflicts", "action:Ready for review"]
    );
    view.update(cx, |view, cx| view.follow(0, page, cx));
    cx.run_until_parked();
    assert_eq!(opened.borrow().as_slice(), [format!("browser:{page}")]);
}
