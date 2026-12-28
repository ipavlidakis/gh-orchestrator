use super::*;

impl<H: Host> Dashboard<H> {
    pub(super) fn header(
        &self,
        data: &Data<'_>,
        p: Palette,
        warning: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let host = self.host.clone();
        let category = menus::category_title(data.settings.category);
        let selection = match data.dashboard.category_count() {
            Some(total) if data.settings.focus.is_some() => {
                let shown = data.dashboard.filtered_rows(data.settings).count();
                format!("{category}   {shown}/{total}")
            }
            Some(total) => format!("{category}   {total}"),
            None => category.to_owned(),
        };
        let glass = !p.solid && H::has_glass();
        if !glass {
            H::category_glass(None, "");
        }
        let visible_selection = selection.clone();
        let category = self
            .menu_trigger(MenuKind::Category, cx, move |open| {
                let outline =
                    glass.then(|| Box::new(H::category_glass_outline) as Box<dyn Fn(gpui::Rgba)>);
                toolbar_pop_up_button(
                    "category",
                    "Category",
                    selection,
                    self.menu
                        .is_some_and(|(kind, _)| kind == MenuKind::Category),
                    outline,
                    p,
                    move |window, cx| open(window, cx),
                )
            })
            .when(glass, |picker| {
                div()
                    .flex_none()
                    .child(picker)
                    .on_children_prepainted(move |children, _, _| {
                        H::category_glass(children.first().copied(), &visible_selection)
                    })
            });
        let focus = data.settings.focus.clone();
        let mut filter_palette = p;
        filter_palette.foreground = if focus.is_some() {
            p.accent
        } else {
            p.foreground
        };
        column()
            .w_full()
            .px(px(14.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                row()
                    .child(mark())
                    .child(category)
                    .child(div().flex_1())
                    .when(
                        *data.dashboard.status() == DashboardStatus::Loading,
                        |bar| {
                            bar.child(spinner("dashboard-refresh", "Refreshing pull requests", p))
                        },
                    )
                    .child(self.header_actions(filter_palette, p, focus.is_some(), warning, cx)),
            )
            .when_some(focus, |header, focus| {
                header.child(
                    row()
                        .child(icon("line.3.horizontal.decrease", p.accent))
                        .child(
                            label(format!("Filtered to {focus}"), 11.5, p.secondary)
                                .flex_1()
                                .truncate(),
                        )
                        .child(button(
                            "clear-filter",
                            "Clear",
                            ButtonStyle::Small,
                            true,
                            p,
                            move |_, cx| {
                                let host = host.clone();
                                cx.defer(move |cx| {
                                    host.act(
                                        Action::ChangeSettings(SettingsChange::Focus(None)),
                                        cx,
                                    )
                                });
                            },
                        )),
                )
            })
    }

    fn header_actions(
        &self,
        filter_palette: Palette,
        p: Palette,
        filtered: bool,
        warning: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let glass = !p.solid && H::has_glass();
        let has_warning = warning.is_some();
        if !glass {
            H::glass_layout(None, false, false);
        }
        let actions = [
            (
                MenuKind::Repositories,
                "filter",
                "Filter repositories",
                "line.3.horizontal.decrease",
                filter_palette,
            ),
            (MenuKind::Sort, "sort", "Sort", "arrow.up.arrow.down", p),
            (MenuKind::More, "more", "More", "ellipsis", p),
        ];
        row()
            .relative()
            .when_some(warning, |group, warning| {
                let dashboard = cx.entity().downgrade();
                let mut warning_palette = p;
                warning_palette.foreground = p.warning;
                let outline = glass.then(|| {
                    Box::new(|color| H::glass_outline(3, color)) as Box<dyn Fn(gpui::Rgba)>
                });
                group.child(
                    div()
                        .id("dashboard-access-warning-hover")
                        .on_hover(cx.listener(|view, hovered, _, cx| {
                            view.warning_hovered = *hovered;
                            cx.notify();
                        }))
                        .child(toolbar_status_button(
                            "dashboard-access-warning",
                            warning.to_owned(),
                            "exclamationmark.triangle",
                            outline,
                            warning_palette,
                            move |_, cx| {
                                dashboard
                                    .update(cx, |view, cx| {
                                        view.warning_open = !view.warning_open;
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        )),
                )
            })
            .children(actions.into_iter().enumerate().map(
                |(index, (menu, id, label, symbol, palette))| {
                    self.menu_trigger(menu, cx, move |open| {
                        let outline = glass.then(|| {
                            Box::new(move |color| H::glass_outline(index as u8, color))
                                as Box<dyn Fn(gpui::Rgba)>
                        });
                        toolbar_icon_button(
                            id,
                            label,
                            symbol,
                            IconButtonKind::Push,
                            outline,
                            palette,
                            move |window, cx| open(window, cx),
                        )
                    })
                },
            ))
            .when(glass, |group| {
                group.child(
                    gpui::canvas(
                        move |bounds, _, _| H::glass_layout(Some(bounds), filtered, has_warning),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            })
    }
}

pub(super) fn warning_text(status: &DashboardStatus) -> Option<String> {
    let DashboardStatus::Fresh { warnings } = status else {
        return None;
    };
    if warnings.is_empty() {
        return None;
    }
    let mut seen = BTreeSet::new();
    let details = warnings
        .iter()
        .map(|warning| warning.message.as_str())
        .filter(|message| seen.insert(*message))
        .collect::<Vec<_>>()
        .join("\n");
    Some(format!(
        "Some pull request details are unavailable. {details}"
    ))
}
