//! Fixture data and measurements for the diff. `GHO_FRONTEND_DIFF_DATA` names a JSON
//! file with the changed files. The commands print one `viewer bench` line for each result.
use super::{
    fixture::record,
    handle,
    state::{Read, Resource},
    update,
};
use gpui::{App, Entity, PlatformInput, Window};
use platform_composition_core::viewer::Section;
use pull_request_feature_core::fixture::{base64, page};
use pull_request_feature_ui::NativeDiff;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The runtime reads a patch page in parts of this size.
const PART: usize = 65_535;
const PAGE: usize = 100;

struct Data {
    files: Vec<Value>,
    patches: Vec<Vec<u8>>,
    threads: Vec<Value>,
    /// The new version of each file that has a `text`.
    texts: Vec<(String, String)>,
}

thread_local! {
    static DATA: Option<Data> = load();
}

fn load() -> Option<Data> {
    let path = std::env::var_os("GHO_FRONTEND_DIFF_DATA")?;
    let rows: Vec<Value> = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let files = rows.iter().map(|row| {
        json!({"path":row["path"],"additions":row["additions"],"deletions":row["deletions"],
            "changeType":row["changeType"],"viewerViewedState":row["viewed"]})
    });
    let patches = rows.chunks(PAGE).map(|rows| {
        let nodes: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                json!({"filename":row["path"],"previous_filename":row["previous"],
                    "sha":format!("file-{index}"),"patch":row["patch"]})
            })
            .collect();
        Value::from(nodes).to_string().into_bytes()
    });
    let texts = rows.iter().filter_map(|row| {
        let path = row["path"].as_str()?.to_owned();
        Some((path, row["text"].as_str()?.to_owned()))
    });
    Some(Data {
        texts: texts.collect(),
        files: files.collect(),
        patches: patches.collect(),
        threads: std::env::var_os("GHO_FRONTEND_DIFF_THREADS")
            .and_then(|path| serde_json::from_slice(&std::fs::read(path).ok()?).ok())
            .unwrap_or_default(),
    })
}

/// The response from the data file, or nothing for the standard fixture.
pub(super) fn response(read: &Read, standard: &Value) -> Option<Value> {
    DATA.with(|data| {
        let data = data.as_ref()?;
        let mut response = standard.clone();
        match &read.resource {
            Resource::FileText(path, _) => {
                let text = data.texts.iter().find(|(file, _)| file == path);
                response = text.map_or_else(|| json!({}), |(_, text)| json!({"text":text}));
            }
            Resource::Summary => {
                response["changedFiles"] = json!(data.files.len());
            }
            Resource::Files => {
                let first: usize = read
                    .after
                    .as_ref()
                    .map_or(0, |after| after.parse().unwrap_or(0));
                let end = (first + PAGE).min(data.files.len());
                let next = (end < data.files.len()).then(|| end.to_string());
                response["changedFiles"] = json!(data.files.len());
                response["files"] = page(data.files[first..end].to_vec(), next.as_deref());
            }
            Resource::Patch => {
                let bytes = &data.patches[read.patch.as_ref()?.number - 1];
                let end = (read.offset + PART).min(bytes.len());
                response["bytes"] = base64(&bytes[read.offset..end]).into();
                response["nextOffset"] = (end < bytes.len()).then_some(end).into();
            }
            Resource::FileThreads | Resource::Threads => {
                response = page(data.threads.clone(), None);
            }
            // The comments of a thread of the data file are its replies.
            Resource::FileReplies(ref id) | Resource::Replies(ref id) => {
                let thread = data.threads.iter().find(|row| row["id"] == id.as_str())?;
                response = thread["comments"].clone();
            }
            _ => {}
        }
        Some(response)
    })
}

/// A quiet fixture window is not active, and GPUI limits those to 30 frames per second.
pub(super) fn all_frames(options: &mut gpui::WindowOptions) {
    options.inactive_frame_interval = None;
}

fn epoch(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0., |time| time.as_secs_f64() * 1_000.)
}

pub(super) fn command(id: u64, line: &str, cx: &mut App) -> bool {
    let Some(line) = line.strip_prefix("diff-") else {
        return false;
    };
    let mut words = line.split(' ');
    let name = words.next().unwrap_or("");
    let values: Vec<f64> = words.filter_map(|word| word.parse().ok()).collect();
    match (name, values.as_slice()) {
        // Proves that a panic outside the lexers ends the app.
        ("panic", _) => panic!("forced by the fixture"),
        ("redraw", _) => update(id, cx, |_| {}),
        ("open", _) => {
            record("bench", &format!("open {}", epoch(SystemTime::now())));
            update(id, cx, |view| view.state.select_section(Section::Files));
            watch(id, "first", cx);
        }
        ("scroll-to", [top]) => with_view(id, cx, |view, _, cx| {
            view.update(cx, |view, cx| view.scroll_to(*top, cx));
        }),
        ("jump", [fraction]) => {
            with_view(id, cx, |view, window, cx| {
                step(
                    view.clone(),
                    Rc::default(),
                    ("jump-frames", None, 1.),
                    Instant::now(),
                    window,
                    cx,
                );
                view.update(cx, |view, cx| {
                    let end = view.height() - f64::from(view.viewport().size.height);
                    record("bench", &format!("jump {}", epoch(SystemTime::now())));
                    view.marks = Default::default();
                    view.scroll_to(end * fraction, cx);
                });
            });
            watch(id, "jump", cx);
        }
        ("steady", [speed, seconds]) => {
            let run = ("steady", Some(*speed), *seconds);
            with_view(id, cx, |view, window, cx| {
                step(view, Rc::default(), run, Instant::now(), window, cx);
            });
        }
        // Moves the document by a clock, as a trackpad does, and not once for each frame.
        ("drive", [speed, seconds]) => {
            let (speed, seconds, start) = (*speed, *seconds, Instant::now());
            with_view(id, cx, |view, window, cx| {
                let run = ("drive-frames", None, seconds);
                step(view, Rc::default(), run, start, window, cx);
            });
            cx.spawn(async move |cx| {
                let mut from = None;
                while start.elapsed().as_secs_f64() < seconds {
                    cx.update(|cx| {
                        with_view(id, cx, |view, _, cx| {
                            view.update(cx, |view, cx| {
                                let from = *from.get_or_insert(view.scroll());
                                view.scroll_to(from + start.elapsed().as_secs_f64() * speed, cx);
                            });
                        });
                    });
                    let executor = cx.background_executor();
                    executor.timer(Duration::from_millis(8)).await;
                }
                record("bench", "drive end");
            })
            .detach();
        }
        // Holds the scroll bar at a point and moves the pointer to another height by a clock.
        ("hold", [x, from, to, seconds]) => {
            let (x, from, to, seconds) = (*x, *from, *to, *seconds);
            let start = Instant::now();
            pointer(id, (x, from), Press::Down(1), cx);
            with_view(id, cx, |view, window, cx| {
                let run = ("drive-frames", None, seconds);
                step(view, Rc::default(), run, start, window, cx);
            });
            cx.spawn(async move |cx| {
                loop {
                    let part = (start.elapsed().as_secs_f64() / seconds).min(1.);
                    let press = if part < 1. { Press::Move } else { Press::Up };
                    cx.update(|cx| pointer(id, (x, from + (to - from) * part), press, cx));
                    if part == 1. {
                        break;
                    }
                    let executor = cx.background_executor();
                    executor.timer(Duration::from_millis(8)).await;
                }
            })
            .detach();
        }
        ("more-files", _) => update(id, cx, |view| view.state.next(Resource::Files)),
        // Presses at the first point, moves to each later one, and lets go.
        ("drag", [x, y, rest @ ..]) => {
            let mut points = vec![((*x, *y), Press::Down(1))];
            let moves = rest.as_chunks::<2>().0.iter();
            points.extend(moves.map(|to| ((to[0], to[1]), Press::Move)));
            points.extend(points.last().map(|(point, _)| (*point, Press::Up)));
            for (point, press) in points {
                pointer(id, point, press, cx);
                with_view(id, cx, |view, _, cx| {
                    let scroll = view.read(cx).scroll();
                    record("bench", &format!("drag {scroll:.1}"));
                });
            }
        }
        ("click", [x, y, count]) => {
            pointer(id, (*x, *y), Press::Down(*count as usize), cx);
            pointer(id, (*x, *y), Press::Up, cx);
        }
        ("tree", _) => {
            if let Some(window) = handle(id, cx) {
                let tree = window.update(cx, |_, window, _| window.debug_a11y_tree_json());
                record("tree", &tree.ok().flatten().unwrap_or_default());
            }
        }
        _ => return false,
    }
    true
}

#[derive(Clone, Copy)]
enum Press {
    /// The number of this press in a double or triple click.
    Down(usize),
    Move,
    Up,
}

/// Sends one event of the left mouse button to the GPUI window. The system pointer stays.
fn pointer(id: u64, (x, y): (f64, f64), press: Press, cx: &mut App) {
    let position = gpui::point(gpui::px(x as f32), gpui::px(y as f32));
    let event = match press {
        Press::Down(click_count) => PlatformInput::MouseDown(gpui::MouseDownEvent {
            position,
            click_count,
            ..Default::default()
        }),
        Press::Move => PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position,
            pressed_button: Some(gpui::MouseButton::Left),
            ..Default::default()
        }),
        Press::Up => PlatformInput::MouseUp(gpui::MouseUpEvent {
            position,
            click_count: 1,
            ..Default::default()
        }),
    };
    if let Some(window) = handle(id, cx) {
        let _ = gpui::AnyWindowHandle::from(window).update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_event(event, cx);
        });
    }
}

fn with_view(
    id: u64,
    cx: &mut App,
    action: impl FnOnce(Entity<NativeDiff>, &mut Window, &mut App),
) {
    if let Some(handle) = handle(id, cx) {
        let _ = handle.update(cx, |viewer, window, cx| {
            if let Some(view) = viewer.native_diff.clone() {
                action(view, window, cx);
            }
        });
    }
}

/// Prints the first frames with code and with colours.
fn watch(id: u64, name: &'static str, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut plain = 0;
        for _ in 0..2_000 {
            cx.background_executor()
                .timer(Duration::from_millis(5))
                .await;
            let mut marks = None;
            cx.update(|cx| {
                with_view(id, cx, |view, _, cx| marks = Some(view.read(cx).marks));
            });
            if let Some(line) = marks.and_then(|marks| marks.line) {
                // Some text has no syntax colours. The second time is then zero.
                let color = marks.and_then(|marks| marks.color);
                plain += 1;
                if color.is_some() || plain == 300 {
                    let color = color.map_or(0., epoch);
                    record("bench", &format!("{name} {} {color}", epoch(line)));
                    return;
                }
            }
        }
        record("bench", &format!("{name} timeout"));
    })
    .detach();
}

/// Keeps the time of each frame for some seconds. A speed moves the document.
fn step(
    view: Entity<NativeDiff>,
    times: Rc<RefCell<Vec<f64>>>,
    run: (&'static str, Option<f64>, f64),
    start: Instant,
    window: &mut Window,
    cx: &mut App,
) {
    let elapsed = start.elapsed().as_secs_f64();
    times.borrow_mut().push(elapsed * 1_000.);
    if elapsed >= run.2 {
        record("bench", &format!("{} {}", run.0, json!(*times.borrow())));
        return;
    }
    view.update(cx, |view, cx| {
        if let Some(speed) = run.1 {
            view.scroll_to(elapsed * speed, cx);
        }
        cx.notify();
    });
    window.on_next_frame(move |window, cx| step(view, times, run, start, window, cx));
}
