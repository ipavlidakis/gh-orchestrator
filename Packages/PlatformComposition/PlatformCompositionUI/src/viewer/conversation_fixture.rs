//! Drives the native Conversation proof. The shipping app has no such window.

use super::{native, route};
use gpui::{AnyWindowHandle, App, AppContext, Entity, Window, WindowHandle, px, size};
use pull_request_feature_core::state::{Read, Resource};
use pull_request_feature_ui::commands::Commands;
use pull_request_feature_ui::{ConversationView, OpenLink, conversation_samples as samples};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc, time::Instant};

thread_local! {
    static WINDOW: RefCell<Option<WindowHandle<ConversationView>>> = const { RefCell::new(None) };
}

/// Gives the web page the same bodies, for captures side by side.
pub(super) fn same_bodies(read: &Read, response: &mut Value) {
    if std::env::var_os("GHO_CONVERSATION_PROOF").is_none() {
        return;
    }
    let all = samples::samples();
    match read.resource {
        Resource::Summary => response["bodyHTML"] = json!(all[0].html),
        Resource::Activity => {
            if let Some(nodes) = response["nodes"].as_array_mut() {
                for (node, sample) in nodes.iter_mut().zip(&all[1..]) {
                    node["bodyHTML"] = json!(sample.html);
                }
            }
        }
        _ => {}
    }
}

fn record(kind: &str, value: &str) {
    super::fixture::record(kind, value);
}

fn open(composition: &crate::Composition, content: &str, width: f32, cx: &mut App) {
    let sources = match content {
        "blocks" => samples::blocks(),
        "paragraph" => samples::paragraph(),
        count => match count.parse() {
            Ok(0) | Err(_) => samples::samples(),
            Ok(count) => samples::long(count),
        },
    };
    let weak = Rc::downgrade(composition);
    let link: OpenLink = Rc::new(move |url, cx| {
        if let Some(composition) = weak.upgrade() {
            record("conversation-link", url);
            route(&composition, url, cx);
        }
    });
    if let Some(old) = WINDOW.take() {
        old.update(cx, |_, window, _| window.remove_window()).ok();
    }
    let options = crate::window_options(Some("Conversation proof"), width, 900., cx);
    let pending = cx.open_window(options, move |window, cx| {
        crate::platform::observe_appearance(window);
        let start = Instant::now();
        let menu = cx.global::<Commands>().show_menu;
        let view = cx.new(|cx| ConversationView::new(&sources, link, menu, cx));
        record("conversation-parse", &format!("{:?}", start.elapsed()));
        let focus = view.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        view
    });
    cx.spawn(async move |cx| {
        let Ok(handle) = pending.await else { return };
        cx.update(|cx| {
            handle.update(cx, |_, window, _| native::show(window)).ok();
            WINDOW.set(Some(handle));
            record("conversation", "open");
        });
    })
    .detach();
}

pub(super) fn command(composition: &crate::Composition, line: &str, cx: &mut App) -> bool {
    let Some(line) = line.strip_prefix("proof-") else {
        return false;
    };
    let fields: Vec<_> = line.split_whitespace().collect();
    if let ["open", content, width] = fields[..] {
        if let Ok(width) = width.parse() {
            open(composition, content, width, cx);
        }
        return true;
    }
    let Some(handle) = WINDOW.with_borrow(|window| *window) else {
        record("conversation", "no window");
        return true;
    };
    let Ok(view) = handle.entity(cx) else {
        return true;
    };
    AnyWindowHandle::from(handle)
        .update(cx, |_, window, cx| run(&view, &fields, window, cx))
        .ok();
    true
}

fn run(view: &Entity<ConversationView>, fields: &[&str], window: &mut Window, cx: &mut App) {
    window.draw(cx).clear(cx);
    match fields {
        ["places"] => {
            for (url, x, y) in view.read(cx).link_places() {
                record("conversation-link-at", &format!("{x} {y} {url}"));
            }
            for (card, text, [x, y, w, h]) in view.read(cx).text_places() {
                record(
                    "conversation-text",
                    &format!("{card} {x} {y} {w} {h} {text:?}"),
                );
            }
        }
        // Posts real events to the application: a press, a drag and a release.
        ["drag", x1, y1, x2, y2, clicks] => {
            let numbers: Vec<f64> = [x1, y1, x2, y2]
                .iter()
                .filter_map(|n| n.parse().ok())
                .collect();
            if let (&[x1, y1, x2, y2], Ok(clicks)) = (&numbers[..], clicks.parse()) {
                native::fixture_drag(window, [x1, y1, x2, y2], clicks);
            }
        }
        ["copy"] => native::fixture_copy(window),
        ["clipboard"] => {
            let text = cx.read_from_clipboard().and_then(|item| item.text());
            record("conversation-clipboard", &format!("{text:?}"));
        }
        ["selection"] => {
            record(
                "conversation-selection",
                &format!("{:?}", view.read(cx).selected_text()),
            );
        }
        ["key", supplied] => {
            let key = match *supplied {
                "tab" => "tab",
                "shift-tab" => "shift-tab",
                "enter" => "enter",
                "cmd-a" => "cmd-a",
                "cmd-c" => "cmd-c",
                "up" => "up",
                "down" => "down",
                "pageup" => "pageup",
                "pagedown" => "pagedown",
                "home" => "home",
                "end" => "end",
                "space" => "space",
                _ => return,
            };
            if let Ok(key) = gpui::Keystroke::parse(key) {
                let handled = window.dispatch_keystroke(key, cx);
                record("conversation-key-handled", &handled.to_string());
            }
        }
        ["scroll", distance] => {
            if let Ok(distance) = distance.parse() {
                view.update(cx, |view, cx| view.scroll_by(distance, cx));
            }
        }
        // Turns the wheel sideways over a point.
        ["wheel", x, y, distance] => {
            if let (Ok(x), Ok(y), Ok(distance)) =
                (x.parse::<f32>(), y.parse::<f32>(), distance.parse::<f32>())
            {
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position: gpui::point(px(x), px(y)),
                        delta: gpui::ScrollDelta::Pixels(gpui::point(px(distance), px(0.))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
        }
        ["resize", width, height] => {
            if let (Ok(width), Ok(height)) = (width.parse(), height.parse()) {
                window.resize(size(px(width), px(height)));
            }
        }
        ["capture", name] if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
            if let Some(directory) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY") {
                let path = std::path::PathBuf::from(directory).join(format!("{name}.png"));
                crate::fixture::capture_window(window, path);
            }
        }
        // Times whole frames while the list scrolls.
        ["frames", count, step] => {
            let (Ok(count), Ok(step)) = (count.parse::<usize>(), step.parse::<f32>()) else {
                return;
            };
            let mut times: Vec<_> = (0..count)
                .map(|_| {
                    view.update(cx, |view, cx| view.scroll_by(step, cx));
                    let start = Instant::now();
                    window.draw(cx).clear(cx);
                    start.elapsed()
                })
                .collect();
            times.sort();
            if let Some(worst) = times.last() {
                let at = |part: usize| times[(times.len() - 1) * part / 100];
                record(
                    "conversation-frames",
                    &format!(
                        "n={count} median={:?} p95={:?} max={worst:?}",
                        at(50),
                        at(95)
                    ),
                );
            }
        }
        ["accessibility"] => native::fixture_accessibility(window),
        ["press-link"] => native::fixture_press_link(window),
        _ => record("conversation", "unknown command"),
    }
}
