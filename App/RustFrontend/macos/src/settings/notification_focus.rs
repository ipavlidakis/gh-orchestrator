use gh_design_system::{Palette, control};
use gpui::{
    App, Div, ElementId, FocusHandle, ScrollHandle, SharedString, Stateful, Window, canvas,
    prelude::*, px,
};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct NotificationFocus {
    handles: RefCell<HashMap<ElementId, FocusHandle>>,
    previous: RefCell<Option<FocusHandle>>,
    pub scroll: ScrollHandle,
}

impl NotificationFocus {
    pub fn render<'a>(&'a self, window: &Window, cx: &'a App) -> Controls<'a> {
        let focused = window.focused(cx);
        let mut previous = self.previous.borrow_mut();
        let reveal = if *previous == focused {
            None
        } else {
            focused.clone()
        };
        *previous = focused;
        Controls {
            focus: self,
            reveal,
            cx,
        }
    }

    pub fn reset(&self) {
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.previous.borrow_mut().take();
    }
}

pub(super) struct Controls<'a> {
    focus: &'a NotificationFocus,
    reveal: Option<FocusHandle>,
    cx: &'a App,
}

impl Controls<'_> {
    pub fn button(
        &self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        p: Palette,
        action: impl Fn(&mut App) + Clone + 'static,
    ) -> Stateful<Div> {
        let id = id.into();
        let handle = self
            .focus
            .handles
            .borrow_mut()
            .entry(id.clone())
            .or_insert_with(|| self.cx.focus_handle().tab_stop(true))
            .clone();
        let scroll = self.focus.scroll.clone();
        control(id, title, p, action).track_focus(&handle).when(
            self.reveal.as_ref() == Some(&handle),
            |button| {
                button.relative().child(
                    canvas(
                        move |bounds, window, _| {
                            let viewport = scroll.bounds();
                            let difference = if bounds.top() < viewport.top() {
                                viewport.top() - bounds.top()
                            } else if bounds.bottom() > viewport.bottom() {
                                viewport.bottom() - bounds.bottom()
                            } else {
                                return;
                            };
                            let mut offset = scroll.offset();
                            offset.y += difference;
                            let scroll = scroll.clone();
                            window.on_next_frame(move |window, _| {
                                scroll.set_offset(offset);
                                window.refresh();
                            });
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            },
        )
    }
}
