//! A window with the text editor for the desktop checks. No screen of the app
//! uses the editor of more than one line yet. `GHO_EDITOR_PAGE` opens it in the
//! place of the app, in the fixture build only.

use gh_design_system::{
    BackTab, Palette, Paste, Tab, TextField, TextFieldKind, TextFieldModel, bind_text_field_keys,
};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, Entity, Focusable, KeyBinding, Keystroke,
    Render, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use std::time::Instant;

/// The longest text that the host accepts.
const LIMIT: usize = 256 * 1024;

struct Page {
    area: Entity<TextField>,
    line: Entity<TextField>,
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window.appearance(), true);
        div()
            // As the root of the app: Tab moves on from a field of one line.
            .on_action(cx.listener(|_, _: &Tab, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &BackTab, window, cx| window.focus_prev(cx)))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .bg(p.content)
            .text_color(p.foreground)
            .text_size(px(14.))
            .child("Comment")
            .child(div().h(px(220.)).child(self.area.clone()))
            .child("Next field")
            .child(div().h(px(28.)).child(self.line.clone()))
    }
}

fn model(label: &str, placeholder: &str) -> TextFieldModel {
    TextFieldModel {
        kind: TextFieldKind::Text,
        label: label.into(),
        placeholder: placeholder.into(),
        value: String::new(),
    }
}

/// `measure` also times a paste of the longest text. A submit goes to the file
/// that `GHO_EDITOR_OUT` names.
pub fn open(cx: &mut App, measure: bool) {
    bind_text_field_keys(cx);
    cx.bind_keys([
        KeyBinding::new("tab", Tab, None),
        KeyBinding::new("shift-tab", BackTab, None),
    ]);
    let out = std::env::var_os("GHO_EDITOR_OUT");
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(440.), px(340.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("GHOrchestrator Editor".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        let area = cx.new(|cx| {
            let submitted = Box::new(move |value: String| {
                if let Some(path) = &out
                    && let Err(error) = std::fs::write(path, value)
                {
                    eprintln!("editor page: cannot write the submit: {error}");
                }
            });
            let model = model("Comment", "Write a comment");
            TextField::area(&model, Box::new(|_| {}), submitted, cx)
        });
        let line = cx
            .new(|cx| TextField::new(&model("Next field", "Tab comes here"), Box::new(|_| {}), cx));
        window.focus(&area.focus_handle(cx), cx);
        if measure {
            let lines = "A pasted line of a log, about eighty characters long, as a CI has.\n";
            let one = "one long line without a break ";
            let texts = [("lines", lines), ("one line", one)]
                .map(|(name, part)| (name, part.repeat(LIMIT / part.len())));
            // The first frames are not the cost of a paste.
            later(window, 30, move |window, cx| time(texts.into(), window, cx));
        }
        cx.new(|_| Page { area, line })
    });
    cx.spawn(async move |cx| {
        if let Err(error) = opened.await {
            eprintln!("editor page: no window: {error}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

fn later(window: &mut Window, frames: u32, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    window.on_next_frame(move |window, cx| match frames {
        0 => then(window, cx),
        _ => later(window, frames - 1, then),
    });
    window.refresh();
}

/// Prints the time from a paste, and then from a key, to the frame after it.
fn time(mut texts: Vec<(&'static str, String)>, window: &mut Window, cx: &mut App) {
    let Some((name, text)) = texts.pop() else {
        println!("editor page: measured");
        return;
    };
    let bytes = text.len();
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    let paste = Instant::now();
    window.dispatch_action(Box::new(Paste), cx);
    later(window, 1, move |window, cx| {
        println!(
            "editor page: paste of {bytes} bytes, {name}: {:?}",
            paste.elapsed()
        );
        let key = Instant::now();
        if let Ok(backspace) = Keystroke::parse("backspace") {
            window.dispatch_keystroke(backspace, cx);
        }
        later(window, 1, move |window, cx| {
            println!("editor page: key after it, {name}: {:?}", key.elapsed());
            for keys in ["ctrl-a", "backspace"] {
                if let Ok(keys) = Keystroke::parse(keys) {
                    window.dispatch_keystroke(keys, cx);
                }
            }
            later(window, 5, move |window, cx| time(texts, window, cx));
        });
    });
}
