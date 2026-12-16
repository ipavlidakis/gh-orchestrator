use crate::{BackTab, Press, Tab, platform};
use gh_rust_frontend::dashboard::{BackendFailure, CheckVerdict, QuotaBucket};
use gpui::{
    AccessibleAction, App, Context, Div, ElementId, FocusHandle, FontWeight, RenderImage, Rgba,
    Role, SharedString, Stateful, Toggled, Window, div, img, prelude::*, px, rgb,
};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Rgba,
    pub foreground: Rgba,
    pub secondary: Rgba,
    pub border: Rgba,
    pub card: Rgba,
    pub accent: Rgba,
    pub success: Rgba,
    pub danger: Rgba,
    pub warning: Rgba,
    pub solid: bool,
}

impl Palette {
    pub fn current() -> Self {
        let (dark, solid) = platform::appearance();
        if dark {
            Self {
                background: rgb(0x232326),
                foreground: rgb(0xeeeeef),
                secondary: rgb(0xb4b3b8),
                border: rgb(0x53525a),
                card: rgb(0x2d2d31),
                accent: rgb(0xb5a6ff),
                success: rgb(0x56d364),
                danger: rgb(0xff7b72),
                warning: rgb(0xf0a050),
                solid,
            }
        } else {
            Self {
                background: rgb(0xf7f7f8),
                foreground: rgb(0x202026),
                secondary: rgb(0x5c5c63),
                border: rgb(0xdcdbe1),
                card: rgb(0xffffff),
                accent: rgb(0x3b2f88),
                success: rgb(0x1a7f37),
                danger: rgb(0xb4202b),
                warning: rgb(0x8a4a00),
                solid,
            }
        }
    }
}

pub fn row() -> Div {
    div().flex().items_center().gap_2().flex_none()
}

pub fn column() -> Div {
    div().flex().flex_col().gap_2()
}

pub fn label(text: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div()
        .text_size(px(size))
        .text_color(color)
        .child(text.into())
}

pub fn card(p: Palette) -> Div {
    column()
        .rounded(px(10.))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .p(px(12.))
}

pub fn control(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let text = text.into();
    button(id, text.clone(), p, action).child(text)
}

pub fn icon_control(
    id: &'static str,
    text: SharedString,
    symbol: &'static str,
    tint: Rgba,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let button = button(id, text.clone(), p, action);
    if let Some(image) = icon(symbol, tint) {
        button
            .w(px(28.))
            .px_0()
            .border_color(p.foreground.opacity(0.))
            .child(image)
    } else {
        button.child(text)
    }
}

type SymbolCache = BTreeMap<(&'static str, u32), Option<Arc<RenderImage>>>;

thread_local! {
    static SYMBOLS: RefCell<SymbolCache> = const { RefCell::new(BTreeMap::new()) };
}

pub fn icon(symbol: &'static str, tint: Rgba) -> Option<gpui::Img> {
    let color = u32::from(tint) >> 8;
    SYMBOLS
        .with(|symbols| {
            symbols
                .borrow_mut()
                .entry((symbol, color))
                .or_insert_with(|| platform::symbol(symbol, color).map(Arc::new))
                .clone()
        })
        .map(|symbol| img(symbol).w(px(14.)).h(px(14.)))
}

pub fn mark() -> Div {
    row()
        .justify_center()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(7.))
        .bg(rgb(0x3b2f88))
        .children(icon("arrow.triangle.branch", rgb(0xffffff)))
}

fn button(
    id: impl Into<ElementId>,
    text: SharedString,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let mouse = action.clone();
    let keyboard = action.clone();
    div()
        .id(id)
        .focusable()
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(text)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .min_h(px(28.))
        .px_2()
        .rounded(px(7.))
        .border_1()
        .border_color(p.border)
        .hover(move |style| style.bg(p.accent.opacity(0.08)))
        .focus(move |style| style.border_color(p.accent))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let mouse = mouse.clone();
            cx.defer(mouse);
        })
        .on_action(move |_: &Press, _, cx| {
            let keyboard = keyboard.clone();
            cx.stop_propagation();
            cx.defer(keyboard);
        })
        .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
            let action = action.clone();
            cx.defer(action);
        })
}

pub fn toggled(control: Stateful<Div>, on: bool, role: Role) -> Stateful<Div> {
    control
        .role(role)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
}

pub fn root<T: 'static>(body: Div, focus: &FocusHandle, cx: &Context<T>) -> Stateful<Div> {
    body.id("root")
        .track_focus(focus)
        .on_action(cx.listener(|_, _: &Tab, window, cx| window.focus_next(cx)))
        .on_action(cx.listener(|_, _: &BackTab, window, cx| window.focus_prev(cx)))
}

pub fn focus_first(focus: &FocusHandle, window: &mut Window, cx: &mut App) {
    window.focus(focus, cx);
    window.on_next_frame(|window, cx| window.focus_next(cx));
}

pub fn chip(text: &str, color: Rgba) -> Div {
    label(text.to_owned(), 11.5, color)
        .px_2()
        .py(px(2.))
        .rounded(px(6.))
        .bg(color.opacity(0.14))
}

pub fn verdict(value: CheckVerdict, p: Palette) -> (&'static str, Rgba) {
    match value {
        CheckVerdict::Pending => ("Checks pending", p.warning),
        CheckVerdict::Passed => ("Checks passed", p.success),
        CheckVerdict::Failed => ("Checks failed", p.danger),
        CheckVerdict::Missing => ("No checks", p.secondary),
        CheckVerdict::Withheld => ("Checks unavailable", p.secondary),
    }
}

pub fn failure(error: &BackendFailure) -> String {
    match error {
        BackendFailure::Unavailable => "GitHub service unavailable. Refresh to retry.".into(),
        BackendFailure::Incompatible => "The bundled GitHub service could not be verified. Reopen a signed copy of GHOrchestrator.".into(),
        BackendFailure::AuthenticationRequired => "Your GitHub session expired. Sign in again.".into(),
        BackendFailure::AccessDenied => "GitHub denied access. Check your account permissions and retry.".into(),
        BackendFailure::Cancelled => "Request cancelled.".into(),
        BackendFailure::StaleReference => "The pull request changed. Refresh and try again.".into(),
        BackendFailure::RateLimited { bucket, retry_at_ms } => {
            let bucket = match bucket {
                QuotaBucket::Rest => "REST",
                QuotaBucket::GraphQl => "GraphQL",
                QuotaBucket::Secondary => "secondary",
            };
            let retry = retry_at_ms.map(|time| {
                let minutes = (time.saturating_sub(now_ms()).max(0) + 59_999) / 60_000;
                if minutes == 0 { " Try again now.".into() } else { format!(" Try again in {minutes} min.") }
            }).unwrap_or_default();
            format!("GitHub {bucket} rate limit reached.{retry}")
        }
        BackendFailure::Request { status, message } => {
            status.map_or_else(|| message.clone(), |status| format!("{message} HTTP {status}."))
        }
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}
