//! Opens one window drawn by the pinned GPUI with the shared design system.
//! All data is synthetic. `check_window.py` checks a capture of the window.
#![forbid(unsafe_code)]

use gh_design_system::{
    ButtonStyle, GpuiControls, GpuiMenus, MenuPort, Palette, StatusTone, TextFieldHandle,
    TextFieldKind, TextFieldModel, TextFieldPort, bind_menu_keys, bind_text_field_keys, button,
    card, column, family, icon, icon_button, label,
    menu::{Menu, MenuEntry, MenuItem},
    menu_layer,
    octicons::{Octicons, SYMBOLS},
    row, set_icon_source, status_chip, typography,
};
use gpui::{
    App, Bounds, Context, MouseButton, Pixels, QuitMode, Render, TextRun, TitlebarOptions, Window,
    WindowBounds, WindowOptions, black, div, font, prelude::*, px, size,
};
use std::{cell::Cell, rc::Rc, time::Duration};

/// `check_window.py` and the workflow find the window by this title.
const TITLE: &str = "GHOrchestrator portable proof";
/// A forgotten run closes itself.
const LIFETIME: Duration = Duration::from_secs(120);

struct Proof {
    presses: usize,
    /// Where the menu button is, from the last frame.
    menu_button: Rc<Cell<Option<Bounds<Pixels>>>>,
    field: Option<Box<dyn TextFieldHandle>>,
}

/// A menu with each kind of entry, long enough to scroll in this window.
fn menu() -> Menu {
    let item = |id: &str, title: &str, enabled, checked| {
        MenuEntry::Item(MenuItem {
            id: id.into(),
            title: title.into(),
            enabled,
            checked,
            shortcut: None,
        })
    };
    let mut entries = vec![
        MenuEntry::Section("Synthetic menu".into()),
        item("copy", "Copy", true, false),
        item("unavailable", "Unavailable", false, false),
        item("checked", "Checked", true, true),
        MenuEntry::Separator,
    ];
    entries.extend((1..=30).map(|number| {
        let id = format!("row-{number}");
        item(&id, &format!("Row {number}"), true, false)
    }));
    Menu {
        title: "Proof menu".into(),
        entries,
    }
}

/// Opens the menu at `anchor` and prints what the person chose.
fn open_menu(anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let done = |choice: Option<String>| println!("menu: {}", choice.as_deref().unwrap_or("none"));
    GpuiMenus.show_menu(&menu(), anchor, window, cx, Box::new(done));
    println!("menu opened");
}

/// The width of ten of one character in the monospace family of this system.
fn width(character: char, window: &Window) -> f32 {
    let text = character.to_string().repeat(10);
    let run = TextRun {
        len: text.len(),
        font: font(family::monospace()),
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), px(13.), &[run], None);
    line.width.into()
}

impl Render for Proof {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A fixed light palette gives the capture check known colours.
        let p = Palette::new(false, true);
        let view = cx.entity();
        let (bounds, anchor) = (self.menu_button.clone(), self.menu_button.clone());
        column()
            .size_full()
            .p(px(16.))
            .bg(p.background)
            .text_color(p.foreground)
            // A right press opens the menu at the pointer, as a context menu does.
            .on_mouse_down(MouseButton::Right, |event, window, cx| {
                let point = Bounds::new(event.position, size(px(0.), px(0.)));
                open_menu(point, window, cx);
            })
            .child(menu_layer())
            // The capture scripts click here, so the field stays first.
            .child(
                div()
                    .h(px(28.))
                    .flex_none()
                    .children(self.field.as_ref().map(|field| field.view())),
            )
            .child(label(TITLE, typography::DISPLAY_TITLE, p.foreground))
            .child(
                label("iiiiiiii WWWWWWWW 0O 1l", typography::BODY, p.foreground)
                    .font_family(family::monospace()),
            )
            .child(
                row()
                    // A control menu opens below its button. The capture scripts
                    // click here, so the button stays first in this row.
                    .child(
                        div()
                            .child(button(
                                "menu",
                                "Menu",
                                ButtonStyle::Primary,
                                true,
                                p,
                                move |window, cx: &mut App| {
                                    if let Some(anchor) = anchor.get() {
                                        open_menu(anchor, window, cx);
                                    }
                                },
                            ))
                            .on_children_prepainted(move |children, _, _| {
                                bounds.set(children.first().copied())
                            }),
                    )
                    .child(button(
                        "press",
                        "Press me",
                        ButtonStyle::Primary,
                        true,
                        p,
                        move |_, cx: &mut App| {
                            view.update(cx, |view, cx| {
                                view.presses += 1;
                                cx.notify();
                            })
                        },
                    ))
                    .child(label(
                        format!("Pressed {} times", self.presses),
                        typography::BODY,
                        p.secondary,
                    )),
            )
            .children([p, Palette::new(true, true)].map(icons))
            .child(
                div()
                    .id("list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(column().children((1..=40).map(|number| {
                        card(p).flex_none().child(
                            row()
                                .child(status_chip(
                                    ("status", number as usize),
                                    "Passed",
                                    StatusTone::Success,
                                    p,
                                ))
                                .child(label(
                                    format!("Synthetic pull request #{number}"),
                                    typography::BODY,
                                    p.foreground,
                                )),
                        )
                    }))),
            )
    }
}

/// Every icon, tinted for one appearance, and one in a named button.
fn icons(p: Palette) -> impl IntoElement {
    row()
        .flex_wrap()
        .w_full()
        .p(px(6.))
        .bg(p.card)
        .children(SYMBOLS.iter().map(|name| icon(name, p.foreground)))
        .child(icon_button(
            ("search", usize::from(p.foreground.r > 0.5)),
            "Search",
            "magnifyingglass",
            true,
            p,
            |_, _| {},
        ))
}

fn fail(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            bind_text_field_keys(cx);
            bind_menu_keys(cx);
            family::choose(cx);
            set_icon_source(&Octicons);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(640.), px(480.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(TITLE.into()),
                    ..Default::default()
                }),
                // Do not take the keyboard from the app in use on a developer's machine.
                focus: false,
                ..Default::default()
            };
            let opening = cx.open_window(options, |window, cx| {
                window.on_next_frame(|window, _| {
                    // Callbacks run before presentation, so report on the frame after.
                    window.on_next_frame(|window, cx| {
                        let (narrow, wide) = (width('i', window), width('W', window));
                        if (narrow - wide).abs() > 0.5 {
                            fail(format!(
                                "{} is not monospace: {narrow} {wide}",
                                family::monospace()
                            ));
                        }
                        println!("monospace: {}", family::monospace());
                        #[cfg(target_os = "linux")]
                        println!("compositor: {}", cx.compositor_name());
                        #[cfg(not(target_os = "linux"))]
                        let _ = cx;
                        println!("window drawn");
                    });
                });
                let model = TextFieldModel {
                    kind: TextFieldKind::Search,
                    label: "Search proof".into(),
                    placeholder: "Type here".into(),
                    value: String::new(),
                };
                let edited = Box::new(|value| println!("field: {value}"));
                let field = GpuiControls.mount_text_field(&model, edited, window, cx);
                cx.new(|_| Proof {
                    presses: 0,
                    menu_button: Rc::default(),
                    field,
                })
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    fail(format!("the window did not open: {error:#}"));
                }
                cx.background_executor().timer(LIFETIME).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
}
