use super::*;

impl<H: Host> gpui::Render for Dashboard<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = H::palette(window);
        let background = if p.solid {
            p.background
        } else if H::has_glass() {
            p.background.opacity(0.85)
        } else {
            p.background.opacity(0.96)
        };
        let fills = H::fills_window();
        // The list measures its items without a width, so they need one.
        let width = if fills {
            window.viewport_size().width.into()
        } else {
            WIDTH
        };
        let host = self.host.clone();
        let (content, warning) = host.with_data(|data| {
            let warning = toolbar::warning_text(data.dashboard.status());
            if warning.is_none() {
                self.warning_hovered = false;
                self.warning_open = false;
            }
            let content = column()
                .gap_0()
                .map(|content| {
                    if fills {
                        content.flex_1().min_h_0()
                    } else {
                        content.flex_none().max_h(px(620.))
                    }
                })
                .child(self.header(&data, p, warning.as_deref(), cx))
                .child(div().h(px(1.)).bg(p.border))
                .child(self.listing(&data, p, width, cx))
                .when(data.dashboard.has_snapshot(), |content| {
                    content.child(self.footer(&data, p))
                });
            (content, warning)
        });
        let resize_host = self.host.clone();
        let page = root(
            column()
                .gap_0()
                .size_full()
                // The corners of the panel. A window of the system has its own.
                .when(!fills, |root| root.rounded(px(12.)))
                .bg(background)
                .text_color(p.foreground)
                .text_size(px(12.5))
                .child(content)
                .on_children_prepainted(move |bounds, window, _| {
                    if let Some(bounds) = bounds.first() {
                        let height: f32 = bounds.size.height.into();
                        let host = resize_host.clone();
                        window.on_next_frame(move |window, cx| host.resize(height, window, cx));
                    }
                }),
            &self.focus,
            cx,
        )
        .when_some(
            warning.filter(|_| self.warning_hovered || self.warning_open),
            |root, message| {
                root.child(gpui::deferred(
                    div()
                        .id("dashboard-access-warning-details")
                        .absolute()
                        .top(px(49.))
                        .right(px(14.))
                        .w(px(390.))
                        .max_h((window.viewport_size().height - px(56.)).max(px(0.)))
                        .overflow_y_scroll()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.card)
                        .shadow_md()
                        .px_3()
                        .py_2()
                        .child(label(message, 12.5, p.foreground).whitespace_normal()),
                ))
            },
        )
        .on_action(cx.listener(|view, _: &Dismiss, _, cx| {
            let host = view.host.clone();
            cx.defer(move |cx| host.dismiss(cx));
        }));
        H::frame(page.into_any_element(), window)
    }
}
