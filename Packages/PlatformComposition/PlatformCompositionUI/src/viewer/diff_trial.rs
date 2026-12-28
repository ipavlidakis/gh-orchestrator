//! Fixture data and measurements for the native diff trial. `GHO_FRONTEND_DIFF_DATA` names a JSON
//! file with the changed files. The commands print one `viewer bench` line for each result.
use super::{
    fixture::record,
    handle,
    state::{Read, Resource},
    update,
};
use gpui::{App, Entity, Window};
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
    Some(Data {
        files: files.collect(),
        patches: patches.collect(),
    })
}

/// The response from the data file, or nothing for the standard fixture.
pub(super) fn response(read: &Read, standard: &Value) -> Option<Value> {
    DATA.with(|data| {
        let data = data.as_ref()?;
        let mut response = standard.clone();
        match read.resource {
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
            Resource::FileThreads | Resource::Threads => response = page(Vec::new(), None),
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
        ("web" | "native", _) => update(id, cx, |view| {
            view.shows_native_diff = name == "native";
            view.state.files_version += 1;
        }),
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
            with_view(id, cx, |view, _, cx| {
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
            let run = Rc::new(RefCell::new(Vec::new()));
            let (speed, seconds) = (*speed, *seconds);
            with_view(id, cx, |view, window, cx| {
                step(view, run, speed, seconds, Instant::now(), window, cx);
            });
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
        for _ in 0..2_000 {
            cx.background_executor()
                .timer(Duration::from_millis(5))
                .await;
            let mut marks = None;
            cx.update(|cx| {
                with_view(id, cx, |view, _, cx| marks = Some(view.read(cx).marks));
            });
            if let Some(marks) = marks
                && let (Some(line), Some(color)) = (marks.line, marks.color)
            {
                let text = format!("{name} {} {}", epoch(line), epoch(color));
                record("bench", &text);
                return;
            }
        }
        record("bench", &format!("{name} timeout"));
    })
    .detach();
}

/// Moves the document at a constant speed, and keeps the time of each frame.
fn step(
    view: Entity<NativeDiff>,
    run: Rc<RefCell<Vec<f64>>>,
    speed: f64,
    seconds: f64,
    start: Instant,
    window: &mut Window,
    cx: &mut App,
) {
    let elapsed = start.elapsed().as_secs_f64();
    run.borrow_mut().push(elapsed * 1_000.);
    if elapsed >= seconds {
        record("bench", &format!("steady {}", json!(*run.borrow())));
        return;
    }
    view.update(cx, |view, cx| {
        view.scroll_to(elapsed * speed, cx);
        cx.notify();
    });
    window.on_next_frame(move |window, cx| step(view, run, speed, seconds, start, window, cx));
}
