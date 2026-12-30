use super::activation::{Availability, activate, surface, tooltip};
use crate::{
    Palette,
    icon::{icon_image, sized_icon_image},
};
use gpui::{
    App, ElementId, FocusHandle, FontWeight, Rgba, Role, SharedString, Window, div, prelude::*, px,
    rgb,
};

/// The bezel and size of a text button.
#[derive(Clone, Copy)]
pub enum ButtonStyle {
    Regular,
    Primary,
    Small,
}

/// A labeled push button. Bind the design-system `Press` action to Space and
/// Return in the containing window to support keyboard activation.
pub fn button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    style: ButtonStyle,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let title = title.into();
    button_with_accessible_name(id, title.clone(), title, style, enabled, p, action)
}

/// A push button whose accessible name adds context to its visible title.
pub fn button_with_accessible_name(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    name: impl Into<SharedString>,
    style: ButtonStyle,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let primary = matches!(style, ButtonStyle::Primary);
    let small = matches!(style, ButtonStyle::Small);
    let fill = if primary { primary_fill() } else { p.card };
    let view = surface(p)
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .h(px(if small { 20. } else { 24. }))
        .px(px(if small { 9. } else { 11. }))
        .rounded(px(if small { 5. } else { 6. }))
        .text_size(px(if small { 11. } else { 13. }))
        .font_weight(FontWeight::MEDIUM)
        .when(primary, |view| {
            view.bg(fill).text_color(rgb(0xffffff)).border_color(fill)
        })
        .child(title.clone());
    Availability::new(
        tooltip(activate(view, enabled, true, fill, p, action), title, p),
        enabled,
    )
}

/// The state of a `pill_button`.
#[derive(Clone, Copy)]
pub struct Pill<'a> {
    pub on: bool,
    pub enabled: bool,
    /// The person can never press it, so it only states a value and is not dimmed.
    pub read_only: bool,
    pub focus: Option<&'a FocusHandle>,
}

/// A small round button for a choice of the person, such as a reaction. When `on`, it
/// has an accent tint and border. `content` is a text or an icon; `name` also is the
/// tooltip. Give `focus` to move the focus back to this button later.
pub fn pill_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    content: impl IntoElement,
    pill: Pill<'_>,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let Pill {
        on,
        enabled,
        read_only,
        focus,
    } = pill;
    let name: SharedString = name.into();
    let fill = if on { p.accent.opacity(0.14) } else { p.card };
    let view = surface(p)
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .h(px(24.))
        .px(px(8.))
        .rounded_full()
        .bg(fill)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .when(on, |view| view.border_color(p.accent))
        .when_some(focus, |view, focus| view.track_focus(focus))
        .child(content);
    Availability::new(
        tooltip(activate(view, enabled, true, fill, p, action), name, p),
        enabled || read_only,
    )
}

/// The accessibility behavior of an icon-only control.
#[derive(Clone, Copy)]
pub enum IconButtonKind {
    Push,
    Toggle(bool),
    Menu,
}

/// A quiet icon button with a 28 pt minimum target and a tooltip. The title
/// also supplies the accessible name and the text fallback for a missing icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    symbol: &'static str,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    icon_button_with_kind(id, title, symbol, IconButtonKind::Push, enabled, p, action)
}

/// An icon button that exposes its toggle state or pop-up role.
pub fn icon_button_with_kind(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    symbol: &'static str,
    kind: IconButtonKind,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    icon_button_surface(
        id,
        title,
        symbol,
        kind,
        IconPresentation::Standard { enabled },
        p,
        action,
    )
}

/// The width of the leading toggle in a toolbar.
pub const TOOLBAR_LEADING_TARGET: f32 = 34.;

/// A window toolbar control with a larger symbol and target. A native surface
/// draws the symbol and receives the outline color when supplied.
pub fn toolbar_icon_button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    symbol: &'static str,
    kind: IconButtonKind,
    native_outline: Option<Box<dyn Fn(Rgba)>>,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    icon_button_surface(
        id,
        title,
        symbol,
        kind,
        IconPresentation::Toolbar {
            native_outline,
            tooltip: true,
            unavailable: None,
        },
        p,
        action,
    )
}

/// The leading toolbar toggle where it has nothing to show or hide. It keeps its
/// place, dimmed, outside the Tab order, and its tooltip says why.
pub fn unavailable_toolbar_toggle(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    why: impl Into<SharedString>,
    symbol: &'static str,
    native_outline: Option<Box<dyn Fn(Rgba)>>,
    p: Palette,
) -> impl IntoElement {
    icon_button_surface(
        id,
        title,
        symbol,
        IconButtonKind::Toggle(false),
        IconPresentation::Toolbar {
            native_outline,
            tooltip: true,
            unavailable: Some(why.into()),
        },
        p,
        |_, _| {},
    )
}

/// A toolbar status icon whose caller presents the explanation on hover or activation.
pub fn toolbar_status_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    symbol: &'static str,
    native_outline: Option<Box<dyn Fn(Rgba)>>,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    icon_button_surface(
        id,
        name,
        symbol,
        IconButtonKind::Push,
        IconPresentation::Toolbar {
            native_outline,
            tooltip: false,
            unavailable: None,
        },
        p,
        action,
    )
}

enum IconPresentation {
    Standard {
        enabled: bool,
    },
    Toolbar {
        native_outline: Option<Box<dyn Fn(Rgba)>>,
        tooltip: bool,
        /// Why the control cannot be used now.
        unavailable: Option<SharedString>,
    },
}

fn icon_button_surface(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    symbol: &'static str,
    kind: IconButtonKind,
    presentation: IconPresentation,
    p: Palette,
    action: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let toolbar = matches!(presentation, IconPresentation::Toolbar { .. });
    let why = match &presentation {
        IconPresentation::Toolbar { unavailable, .. } => unavailable.clone(),
        IconPresentation::Standard { .. } => None,
    };
    let enabled =
        why.is_none() && !matches!(presentation, IconPresentation::Standard { enabled: false });
    let has_tooltip = !matches!(
        presentation,
        IconPresentation::Toolbar { tooltip: false, .. }
    );
    let native_outline = match presentation {
        IconPresentation::Toolbar { native_outline, .. } => native_outline,
        IconPresentation::Standard { .. } => None,
    };
    let native_symbol = native_outline.is_some();
    let id = id.into();
    let title = title.into();
    ScaledIcon(move |scale| {
        let fill = p.foreground.opacity(0.);
        let leading = matches!(kind, IconButtonKind::Toggle(_));
        let target = px(if toolbar && leading {
            TOOLBAR_LEADING_TARGET
        } else if toolbar {
            30.
        } else {
            28.
        });
        let view = surface(p)
            .id(id)
            .role(match kind {
                IconButtonKind::Menu => Role::ComboBox,
                IconButtonKind::Push | IconButtonKind::Toggle(_) => Role::Button,
            })
            .when_some(
                match kind {
                    IconButtonKind::Toggle(true) => Some(gpui::Toggled::True),
                    IconButtonKind::Toggle(false) => Some(gpui::Toggled::False),
                    _ => None,
                },
                |view, toggled| view.aria_toggled(toggled),
            )
            .when_some(
                match kind {
                    IconButtonKind::Toggle(shown) if toolbar => Some(shown),
                    _ => None,
                },
                |view, shown| view.aria_expanded(shown),
            )
            .aria_label(title.clone())
            .size(target)
            .rounded(px(8.))
            .border_color(fill)
            .bg(fill);
        let image = if toolbar {
            sized_icon_image(symbol, p.foreground, scale, if leading { 14 } else { 12 })
        } else {
            icon_image(symbol, p.secondary, scale)
        };
        let view = match (native_symbol, image) {
            (true, _) => view,
            (_, Some(image)) => view.child(image),
            (_, None) => view
                .w_auto()
                .min_w(target)
                .px_2()
                .text_size(px(11.))
                .child(title.clone()),
        };
        let view = view.when(native_symbol, |view| view.opacity(0.));
        let control = super::activation::activate_with_outline(
            view,
            enabled,
            true,
            fill,
            p,
            native_symbol,
            action,
        );
        let control = Availability::new(
            control.when(has_tooltip, |control| {
                tooltip(control, why.unwrap_or(title), p)
            }),
            enabled,
        );
        match native_outline {
            Some(outline) => control.with_native_outline(outline),
            None => control,
        }
        .into_any_element()
    })
}

/// The button for a separately hosted menu. Pass the current selection and menu
/// state, and open the menu from the activation callback.
pub fn pop_up_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    selection: impl Into<SharedString>,
    expanded: bool,
    enabled: bool,
    p: Palette,
    open: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let popup = pop_up_surface(id, name, selection.into(), expanded, p)
        .h(px(24.))
        .rounded(px(6.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .rounded(px(4.))
                .bg(primary_fill())
                .child(glyph("chevron.up.chevron.down", "⌃", rgb(0xffffff), 10.)),
        );
    Availability::new(activate(popup, enabled, true, p.card, p, open), enabled)
}

/// A 28 pt toolbar picker. The native outline is also the signal that the
/// platform draws the label, chevron and bezel while GPUI handles interaction.
pub fn toolbar_pop_up_button(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    selection: impl Into<SharedString>,
    expanded: bool,
    native_outline: Option<Box<dyn Fn(Rgba)>>,
    p: Palette,
    open: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let native = native_outline.is_some();
    let fill = if native { p.card.opacity(0.) } else { p.card };
    let popup = pop_up_surface(id, name, selection.into(), expanded, p)
        .h(px(28.))
        .rounded(px(13.))
        .bg(fill)
        .when(native, |popup| popup.border_color(fill).opacity(0.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(16.))
                .child(glyph("chevron.up.chevron.down", "⌃", p.secondary, 9.)),
        );
    let control = Availability::new(
        super::activation::activate_with_outline(popup, true, true, fill, p, native, open),
        true,
    );
    if let Some(outline) = native_outline {
        control.with_native_outline(outline)
    } else {
        control
    }
}

fn pop_up_surface(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    selection: SharedString,
    expanded: bool,
    p: Palette,
) -> gpui::Stateful<gpui::Div> {
    surface(p)
        .id(id)
        .role(Role::ComboBox)
        .aria_label(name)
        .aria_value(selection.clone())
        .aria_expanded(expanded)
        .pl(px(12.))
        .pr(px(6.))
        .gap(px(12.))
        .text_size(px(13.))
        .child(selection)
}

/// An icon-only disclosure for content owned by the caller.
pub fn disclosure(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    expanded: bool,
    enabled: bool,
    keyboard_stop: bool,
    p: Palette,
    change: impl Fn(bool, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let title = title.into();
    let fill = p.foreground.opacity(0.);
    let (symbol, fallback) = if expanded {
        ("arrowtriangle.down.fill", "▾")
    } else {
        ("arrowtriangle.right.fill", "▸")
    };
    let view = surface(p)
        .id(id)
        .role(Role::DisclosureTriangle)
        .aria_label(title.clone())
        .aria_expanded(expanded)
        .size(px(13.))
        .rounded(px(3.))
        .border_color(fill)
        .bg(fill)
        .child(glyph(symbol, fallback, p.secondary, 10.));
    let view = activate(view, enabled, keyboard_stop, fill, p, move |_, cx| {
        change(!expanded, cx)
    });
    Availability::new(tooltip(view, title, p), enabled)
}

/// The accent of a filled control, dark enough for white text.
pub fn primary_fill() -> gpui::Rgba {
    rgb(0x3b2f88)
}

pub(super) fn glyph(
    symbol: &'static str,
    fallback: &'static str,
    tint: gpui::Rgba,
    size: f32,
) -> impl IntoElement {
    ScaledIcon(move |scale| {
        let node = div().flex_none().text_color(tint).text_size(px(size));
        match icon_image(symbol, tint, scale) {
            Some(image) => {
                let square = f32::from(crate::icon::icon_square(size as u16));
                node.flex().child(image.size(px(square)))
            }
            None => node.line_height(px(size)).child(fallback),
        }
        .into_any_element()
    })
}

#[derive(IntoElement)]
struct ScaledIcon<F: FnOnce(f32) -> gpui::AnyElement + 'static>(F);

impl<F: FnOnce(f32) -> gpui::AnyElement + 'static> RenderOnce for ScaledIcon<F> {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        (self.0)(window.scale_factor())
    }
}
