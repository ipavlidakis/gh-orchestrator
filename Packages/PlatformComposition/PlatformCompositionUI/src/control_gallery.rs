use gh_design_system::{
    ButtonStyle, Palette, Segment, SegmentSelection, SegmentSize, StatusTone, Step, badge, button,
    checkbox, disclosure, icon_button, pop_up_button, progress_bar, root, segmented_control,
    status_chip, stepper_arrows, toggle_switch,
};
use gpui::{
    App, AppContext, Bounds, Context, FocusHandle, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Render, Window, div, point, prelude::*,
    px,
};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

pub fn run(cx: &mut App) {
    let Some(directory) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY").map(PathBuf::from)
    else {
        return;
    };
    let dark = std::env::var("GHO_FRONTEND_FIXTURE_APPEARANCE").as_deref() == Ok("dark");
    let options = crate::window_options(Some("Standard controls"), 580., 380., cx);
    let open = cx.open_window(options, move |window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.new(|_| Gallery {
            focus,
            palette: Palette::new(dark, true),
            bounds: Default::default(),
            enabled: true,
            on: false,
            checked: false,
            selected: 0,
            filter: 0,
            value: 1,
            menu: false,
            expanded: false,
        })
    });
    cx.spawn(async move |cx| {
        let Ok(handle) = open.await else {
            eprintln!("gallery could not open");
            cx.update(|cx| cx.quit());
            return;
        };
        cx.update(|cx| {
            crate::fixture::commands(cx, move |command, cx| {
                let fields: Vec<_> = command.split_whitespace().collect();
                if fields.as_slice() == ["quit"] {
                    cx.quit();
                    return;
                }
                let handle: gpui::AnyWindowHandle = handle.into();
                handle
                    .update(cx, |view, window, cx| {
                        if let Ok(view) = view.downcast::<Gallery>() {
                            Gallery::command(&view, &fields, &directory, window, cx);
                        }
                    })
                    .ok();
            });
            println!("ready");
        });
    })
    .detach();
}

struct Gallery {
    focus: FocusHandle,
    palette: Palette,
    bounds: Rc<RefCell<BTreeMap<&'static str, Bounds<Pixels>>>>,
    enabled: bool,
    on: bool,
    checked: bool,
    selected: usize,
    filter: usize,
    value: u8,
    menu: bool,
    expanded: bool,
}

impl Gallery {
    fn command(
        view: &gpui::Entity<Self>,
        fields: &[&str],
        directory: &std::path::Path,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.draw(cx).clear(cx);
        match fields {
            ["key", supplied] => {
                let key = match *supplied {
                    "tab" => "tab",
                    "shift-tab" => "shift-tab",
                    "space" => "space",
                    "enter" => "enter",
                    "left" => "left",
                    "right" => "right",
                    _ => return,
                };
                if let Ok(key) = Keystroke::parse(key) {
                    window.dispatch_keystroke(key, cx);
                }
            }
            ["mouse", kind, name] => {
                let (name, offset) = match *name {
                    "stepper-up" => ("stepper", -6.),
                    "stepper-down" => ("stepper", 6.),
                    name => (name, 0.),
                };
                let mut position = view
                    .read(cx)
                    .bounds
                    .borrow()
                    .get(name)
                    .map_or(point(px(2.), px(2.)), Bounds::center);
                position.y += px(offset);
                let event = match *kind {
                    "move" => PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        ..Default::default()
                    }),
                    "down" => PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    "up" => PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    _ => return,
                };
                window.dispatch_event(event, cx);
            }
            [command @ ("disable" | "reset-focus")] => {
                view.update(cx, |gallery, cx| {
                    if *command == "disable" {
                        gallery.enabled = false;
                    }
                    window.focus(&gallery.focus, cx);
                    cx.notify();
                });
            }
            ["metrics"] => {
                for (id, bounds) in view.read(cx).bounds.borrow().iter() {
                    println!("{id}\t{}\t{}", bounds.size.width, bounds.size.height);
                }
            }
            ["a11y"] => {
                if let Some(tree) = window.debug_a11y_tree_json() {
                    println!("{tree}");
                }
            }
            ["capture", name] if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
                let path = directory.join(format!("{name}.png"));
                match window.render_to_image() {
                    Ok(image) => {
                        if let Err(error) = image.save(path) {
                            eprintln!("gallery could not save image: {error}");
                        }
                    }
                    Err(error) => eprintln!("gallery could not capture frame: {error}"),
                }
            }
            _ => {}
        }
        println!("done");
    }

    fn measured(&self, name: &'static str, control: impl IntoElement) -> gpui::Div {
        let bounds = self.bounds.clone();
        div()
            .flex()
            .child(control)
            .on_children_prepainted(move |children, _, _| {
                if let Some(first) = children.first() {
                    bounds.borrow_mut().insert(name, *first);
                }
            })
    }

    fn row(&self, title: &'static str) -> gpui::Div {
        div().flex().items_center().gap_4().h(px(37.)).child(
            div()
                .w(px(150.))
                .text_color(self.palette.secondary)
                .child(title),
        )
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let enabled = self.enabled;
        let change = |name, next: fn(&mut Self, bool)| {
            let view = cx.entity().downgrade();
            move |value, cx: &mut App| {
                println!("activate {name} {value}");
                view.update(cx, |gallery, cx| {
                    next(gallery, value);
                    cx.notify();
                })
                .ok();
            }
        };
        let report = |name| move |_: &mut Window, _: &mut App| println!("activate {name}");
        let toggle = change("switch", |gallery, value| gallery.on = value);
        let check = change("checkbox", |gallery, value| gallery.checked = value);
        let expand = change("disclosure", |gallery, value| gallery.expanded = value);
        let open = change("pop-up", |gallery, value| gallery.menu = value);
        let menu = self.menu;
        let select = |name, next: fn(&mut Self, usize)| {
            let view = cx.entity().downgrade();
            move |index, cx: &mut App| {
                println!("activate {name} {index}");
                view.update(cx, |gallery, cx| {
                    next(gallery, index);
                    cx.notify();
                })
                .ok();
            }
        };
        let placement = select("segment", |gallery, index| gallery.selected = index);
        let filter = select("filter", |gallery, index| gallery.filter = index);
        let step = {
            let view = cx.entity().downgrade();
            move |step, cx: &mut App| {
                view.update(cx, |gallery, cx| {
                    let delta = match step {
                        Step::Increase => 1,
                        Step::Decrease => -1,
                    };
                    gallery.value = gallery.value.saturating_add_signed(delta);
                    println!("activate stepper {delta} {}", gallery.value);
                    cx.notify();
                })
                .ok();
            }
        };
        let segments = [
            Segment {
                title: "Browser".into(),
                count: None,
                more: false,
                note: None,
            },
            Segment {
                title: "In App".into(),
                count: None,
                more: false,
                note: None,
            },
        ];
        let filters = [
            Segment {
                title: "Open".into(),
                count: Some(12),
                more: false,
                note: None,
            },
            Segment {
                title: "Merged".into(),
                count: None,
                more: false,
                note: None,
            },
        ];

        root(
            div()
                .size_full()
                .flex()
                .flex_col()
                .px_6()
                .py_4()
                .bg(p.background)
                .text_color(p.foreground)
                .text_size(px(13.))
                .child(
                    self.row("Push buttons")
                        .child(self.measured(
                            "button",
                            button(
                                "regular",
                                "Check Now",
                                ButtonStyle::Regular,
                                enabled,
                                p,
                                report("button"),
                            ),
                        ))
                        .child(self.measured(
                            "primary",
                            button(
                                "primary",
                                "Check Now",
                                ButtonStyle::Primary,
                                enabled,
                                p,
                                report("primary"),
                            ),
                        ))
                        .child(self.measured(
                            "small",
                            button(
                                "small",
                                "Check Now",
                                ButtonStyle::Small,
                                enabled,
                                p,
                                report("small"),
                            ),
                        ))
                        .child(self.measured(
                            "icon",
                            icon_button(
                                "refresh",
                                "Refresh",
                                "arrow.clockwise",
                                enabled,
                                p,
                                report("icon"),
                            ),
                        )),
                )
                .child(
                    self.row("Switch and checkbox")
                        .child(self.measured(
                            "switch",
                            toggle_switch("switch", "Launch at login", self.on, enabled, p, toggle),
                        ))
                        .child(self.measured(
                            "checkbox",
                            checkbox("check", "PR approved", self.checked, enabled, p, check),
                        )),
                )
                .child(
                    self.row("Segmented control")
                        .child(self.measured(
                            "segments",
                            segmented_control(
                                "placement",
                                "Open links in",
                                &segments,
                                SegmentSelection {
                                    index: self.selected,
                                    enabled,
                                },
                                SegmentSize::Regular,
                                p,
                                placement,
                            ),
                        ))
                        .child(self.measured(
                            "counted-segments",
                            segmented_control(
                                "filter",
                                "Pull request filter",
                                &filters,
                                SegmentSelection {
                                    index: self.filter,
                                    enabled,
                                },
                                SegmentSize::Large,
                                p,
                                filter,
                            ),
                        )),
                )
                .child(
                    self.row("Stepper arrows")
                        .child(div().child(self.value.to_string()))
                        .child(self.measured(
                            "stepper",
                            stepper_arrows(
                                "stepper",
                                "Refresh interval",
                                enabled && self.value < 4,
                                enabled && self.value > 0,
                                p,
                                step,
                            ),
                        )),
                )
                .child(
                    self.row("Pop-up and disclosure")
                        .child(self.measured(
                            "pop-up",
                            pop_up_button(
                                "menu",
                                "Workflows",
                                "All workflows",
                                menu,
                                enabled,
                                p,
                                move |_, cx| open(!menu, cx),
                            ),
                        ))
                        .child(self.measured(
                            "disclosure",
                            disclosure(
                                "detail",
                                "Check details",
                                self.expanded,
                                enabled,
                                true,
                                p,
                                expand,
                            ),
                        )),
                )
                .child(
                    self.row("Status chips")
                        .child(self.measured(
                            "status",
                            status_chip("success", "Passing", StatusTone::Success, p),
                        ))
                        .child(self.measured(
                            "status-1",
                            status_chip("warning", "Queued", StatusTone::Warning, p),
                        ))
                        .child(self.measured(
                            "status-2",
                            status_chip("danger", "Failed", StatusTone::Danger, p),
                        ))
                        .child(self.measured(
                            "status-3",
                            status_chip("neutral", "Idle", StatusTone::Neutral, p),
                        )),
                )
                .child(
                    self.row("Badge and progress bar")
                        .child(self.measured("badge", badge("badge", "Pull requests", "12", p)))
                        .child(
                            div().w(px(160.)).child(
                                self.measured(
                                    "progress",
                                    progress_bar("progress", "Checks complete", 0.6, p),
                                )
                                .w_full(),
                            ),
                        ),
                ),
            &self.focus,
            cx,
        )
    }
}
