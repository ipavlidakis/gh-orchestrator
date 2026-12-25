use gh_design_system::{
    ListItem, ListSelection, Palette, column, focus_first, form_group, form_row, label, root, row,
    section_header, selectable_list, sidebar_list, table,
};
use gpui::{
    AnyWindowHandle, App, AppContext, Context, Entity, FocusHandle, Global, Keystroke,
    PlatformInput, ScrollDelta, ScrollEvent, Window, WindowHandle, point, prelude::*, px,
};
use std::path::PathBuf;
use std::time::Instant;

struct GalleryWindow(WindowHandle<Gallery>);
impl Global for GalleryWindow {}

struct Gallery {
    dark: bool,
    expanded: bool,
    next_key: usize,
    focus: FocusHandle,
    sidebar: Entity<ListSelection>,
    repositories: Entity<ListSelection>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::new(self.dark, true);
        let repositories = self.repositories.clone();
        let gallery = cx.entity();
        let addition = gallery.clone();
        let content = column()
            .min_w_0()
            .flex_1()
            .gap(px(14.))
            .child(form_group(
                "Notifications",
                [
                    form_row(
                        "Pull request activity",
                        None,
                        label("On", 13., p.secondary),
                        p,
                    ),
                    form_row(
                        "Delivery",
                        Some("For repositories you follow".into()),
                        label("Immediately", 13., p.secondary),
                        p,
                    ),
                ],
                Some("Changes apply to this Mac.".into()),
                p,
            ))
            .child(section_header(
                "repository-disclosure",
                "Repositories".into(),
                self.repositories.read(cx).len(),
                self.expanded,
                move |cx| {
                    gallery.update(cx, |gallery, cx| {
                        gallery.expanded = !gallery.expanded;
                        cx.notify();
                    });
                },
                p,
            ))
            .when(self.expanded, |content| {
                content.child(selectable_list(
                    "Repositories".into(),
                    &self.repositories,
                    154.,
                    move |cx| {
                        let key = addition.update(cx, |gallery, _| {
                            gallery.next_key += 1;
                            format!("added-{}", gallery.next_key)
                        });
                        repositories.update(cx, |list, cx| {
                            list.append(
                                ListItem {
                                    key: key.into(),
                                    label: "Example repository".into(),
                                    symbol: None,
                                },
                                cx,
                            );
                        });
                    },
                    |item, cx| {
                        let window = cx.global::<GalleryWindow>().0;
                        match window
                            .update(cx, |gallery, _, cx| gallery.repositories.read(cx).len())
                        {
                            Ok(count) => eprintln!(
                                "grouped lists removed {} owner window count={count}",
                                item.key
                            ),
                            Err(error) => eprintln!("grouped lists owner window failed: {error}"),
                        }
                    },
                    p,
                    cx,
                ))
            })
            .child(table(
                "delivery-table",
                ["Event".into(), "Delivery".into()],
                [
                    ["Review requested".into(), "Immediately".into()],
                    ["Checks completed".into(), "Summary".into()],
                    ["Pull request merged".into(), "Immediately".into()],
                ],
                p,
            ));
        root(
            row()
                .size_full()
                .items_start()
                .gap(px(20.))
                .p(px(20.))
                .bg(p.background)
                .text_color(p.foreground)
                .child(column().w(px(150.)).child(sidebar_list(
                    "Settings".into(),
                    &self.sidebar,
                    112.,
                    p,
                    cx,
                )))
                .child(content),
            &self.focus,
            cx,
        )
    }
}

fn repository_items() -> impl Iterator<Item = ListItem> {
    (1..=500).map(|index| ListItem {
        key: format!("repository-{index:03}").into(),
        label: format!("example/repository-{index:03}").into(),
        symbol: None,
    })
}

fn open(dark: bool, cx: &mut App) {
    if let Some(window) = cx.try_global::<GalleryWindow>().map(|gallery| gallery.0) {
        if window
            .update(cx, |gallery, _, cx| {
                gallery.dark = dark;
                cx.notify();
            })
            .is_ok()
        {
            return;
        }
        cx.remove_global::<GalleryWindow>();
    }
    let mut options = crate::window_options(Some("Grouped lists"), 720., 560., cx);
    options.show = true;
    options.focus = true;
    let window = cx.open_window(options, move |window, cx| {
        let sidebar = cx.new(|cx| {
            let mut list = ListSelection::new(
                [
                    ("General", "gearshape"),
                    ("GitHub", "person.crop.circle"),
                    ("Notifications", "bell"),
                    ("Diagnostics", "stethoscope"),
                ]
                .map(|(label, symbol)| ListItem {
                    key: symbol.into(),
                    label: label.into(),
                    symbol: Some(symbol),
                })
                .to_vec(),
                cx,
            );
            list.select(2, cx);
            list
        });
        let repositories = cx.new(|cx| {
            let mut list = ListSelection::new(repository_items().collect(), cx);
            list.select(2, cx);
            list
        });
        cx.new(|cx| {
            let focus = cx.focus_handle();
            focus_first(&focus, window, cx);
            Gallery {
                dark,
                expanded: true,
                next_key: 0,
                focus,
                sidebar,
                repositories,
            }
        })
    });
    cx.spawn(async move |cx| match window.await {
        Ok(window) => cx.update(|cx| cx.set_global(GalleryWindow(window))),
        Err(error) => eprintln!("grouped lists fixture window failed: {error}"),
    })
    .detach();
}

pub(super) fn command(line: &str, cx: &mut App) -> bool {
    let Some(command) = line.strip_prefix("grouped-lists ") else {
        return false;
    };
    if matches!(command, "light" | "dark") {
        open(command == "dark", cx);
        return true;
    }
    let Some(window) = cx.try_global::<GalleryWindow>().map(|gallery| gallery.0) else {
        return true;
    };
    let _ = AnyWindowHandle::from(window).update(cx, |view, window, cx| match command {
        "capture" | "capture-scrolling" | "capture-idle" | "capture-benchmark" => {
            if let Some(dir) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY") {
                let gallery = view.downcast::<Gallery>().expect("gallery view");
                let mode = if gallery.read(cx).dark {
                    "dark"
                } else {
                    "light"
                };
                let path = PathBuf::from(dir).join(format!("grouped-lists-{mode}-{command}.png"));
                match window
                    .render_to_image()
                    .and_then(|image| Ok(image.save(path)?))
                {
                    Ok(()) => eprintln!(
                        "grouped lists captured {mode} {command} auto-hide={}",
                        cx.should_auto_hide_scrollbars()
                    ),
                    Err(error) => eprintln!("grouped lists capture failed: {error}"),
                }
            }
        }
        "close" => window.remove_window(),
        "refresh" | "filter-tail" | "filter-selected" => {
            let view = view.downcast::<Gallery>().expect("gallery view");
            view.read(cx).repositories.clone().update(cx, |list, cx| {
                let items = repository_items().filter(|item| match command {
                    "filter-tail" => item.key != "repository-500",
                    "filter-selected" => item.key != "repository-003",
                    _ => true,
                });
                list.replace_items(items.collect(), cx);
            });
        }
        "scroll-far" => scroll_by(-2400., window, cx),
        "single" => {
            let view = view.downcast::<Gallery>().expect("gallery view");
            view.read(cx).repositories.clone().update(cx, |list, cx| {
                list.replace_items(vec![ListItem {
                    key: "last".into(),
                    label: "Last fixture row".into(),
                    symbol: None,
                }], cx);
                list.select(0, cx);
            });
        }
        "a11y" => {
            if let Some(tree) = window.debug_a11y_tree_json() {
                eprintln!("grouped lists a11y {tree}");
            }
        }
        "report" => {
            let view = view.downcast::<Gallery>().expect("gallery view");
            let gallery = view.read(cx);
            eprintln!(
                "grouped lists sidebar={:?} selected={:?} count={} expanded={} auto-hide={} list-focus={} selected-key={:?}",
                gallery.sidebar.read(cx).selected(),
                gallery.repositories.read(cx).selected(),
                gallery.repositories.read(cx).len(),
                gallery.expanded,
                cx.should_auto_hide_scrollbars(),
                gallery.repositories.read(cx).is_focused(window),
                gallery.repositories.read(cx).selected_item().map(|item| &item.key),
            );
        }
        "scroll" => scroll(window, cx),
        "benchmark" => {
            eprintln!(
                "grouped lists display interval {:?}, active={}",
                window.refresh_interval(cx),
                window.is_window_active()
            );
            measure(window, Instant::now(), 0);
        }
        "up" => key("up", window, cx),
        "down" => key("down", window, cx),
        "tab" => key("tab", window, cx),
        "shift-tab" => key("shift-tab", window, cx),
        "enter" => key("enter", window, cx),
        "space" => key("space", window, cx),
        _ => {}
    });
    true
}

fn key(key: &'static str, window: &mut Window, cx: &mut App) {
    window.dispatch_keystroke(Keystroke::parse(key).expect("fixture key"), cx);
}

fn scroll(window: &mut Window, cx: &mut App) {
    scroll_by(-24., window, cx);
}

fn scroll_by(delta: f32, window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: point(px(380.), px(270.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        }),
        cx,
    );
}

// Pace real GPUI scroll events by the display callback, excluding image readback.
fn measure(window: &mut Window, started: Instant, count: u32) {
    if count == 180 {
        eprintln!(
            "grouped lists scroll frames={count} elapsed={:?}",
            started.elapsed()
        );
        return;
    }
    window.on_next_frame(move |window, cx| {
        scroll(window, cx);
        window.refresh();
        measure(window, started, count + 1);
    });
}
