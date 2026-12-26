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
        let host = self.host.clone();
        let content = host.with_data(|data| {
            column()
                .gap_0()
                .flex_none()
                .max_h(px(620.))
                .child(self.header(&data, p, cx))
                .child(div().h(px(1.)).bg(p.border))
                .child(self.listing(&data, p, cx))
                .when(data.dashboard.has_snapshot(), |content| {
                    content.child(self.footer(&data, p))
                })
        });
        let resize_host = self.host.clone();
        root(
            column()
                .gap_0()
                .size_full()
                .rounded(px(12.))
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
        .on_action(cx.listener(|view, _: &Dismiss, _, cx| {
            let host = view.host.clone();
            cx.defer(move |cx| host.dismiss(cx));
        }))
    }
}
