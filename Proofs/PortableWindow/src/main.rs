//! Opens one window drawn by the pinned GPUI with the shared design system.
//! All data is synthetic. `check_window.py` checks a capture of the window.
#![forbid(unsafe_code)]

use gh_design_system::{
    ButtonStyle, Palette, StatusTone, button, card, column, label, row, status_chip, typography,
};
use gpui::{
    App, Bounds, Context, QuitMode, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, size,
};
use std::time::Duration;

/// `check_window.py` and the workflow find the window by this title.
const TITLE: &str = "GHOrchestrator portable proof";
/// A forgotten run closes itself.
const LIFETIME: Duration = Duration::from_secs(120);

struct Proof {
    presses: usize,
}

impl Render for Proof {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A fixed light palette gives the capture check known colours.
        let p = Palette::new(false, true);
        let view = cx.entity();
        column()
            .size_full()
            .p(px(16.))
            .bg(p.background)
            .text_color(p.foreground)
            .child(label(TITLE, typography::DISPLAY_TITLE, p.foreground))
            .child(
                row()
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

fn fail(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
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
                    window.on_next_frame(|_, cx| {
                        #[cfg(target_os = "linux")]
                        println!("compositor: {}", cx.compositor_name());
                        #[cfg(not(target_os = "linux"))]
                        let _ = cx;
                        println!("window drawn");
                    });
                });
                cx.new(|_| Proof { presses: 0 })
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
