mod notification_host;
pub(crate) mod notifications;
#[cfg(feature = "render-fixture")]
pub use notification_host::fixture_select;
pub use notification_host::{notification_event, notification_session_changed};

use crate::{Composition, account, dispatch, failure::failure, platform, updater};
use account_feature_ui::settings_account;
use gh_design_system::{ListSelection, focus_first, root};
use gpui::{App, Context, Entity, FocusHandle, Window, prelude::*};
use notifications_feature_ui::{NotificationFocus, NotificationPane};
use platform_composition_core::{frontend::Event, settings::SettingsChange};
use settings_feature_core::{Navigation, Pane};

pub struct Settings {
    composition: Composition,
    navigation: Navigation,
    focus: FocusHandle,
    sidebar: Entity<ListSelection>,
    notifications: notifications::Pane,
    notification_focus: NotificationFocus,
}

impl Settings {
    pub fn new(cx: &mut Context<Self>, composition: Composition) -> Self {
        let sidebar = cx.new(|cx| {
            let mut list = ListSelection::new(settings_feature_ui::sidebar_items(), cx);
            list.select(0, cx);
            list
        });
        cx.observe(&sidebar, |settings, selection, cx| {
            if let Some(index) = selection.read(cx).selected() {
                let pane = Pane::ALL[index];
                if pane != settings.navigation.selected() {
                    settings.select_pane(pane, cx);
                }
            }
        })
        .detach();
        Self {
            composition,
            navigation: Navigation::default(),
            focus: cx.focus_handle(),
            sidebar,
            notifications: notifications::Pane::default(),
            notification_focus: NotificationFocus::default(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    pub fn show_general(&mut self, cx: &mut Context<Self>) {
        self.select_pane(Pane::General, cx);
    }
}

impl gpui::Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = platform::palette(window);
        let shell = self.composition.borrow();
        let pane = self.navigation.selected();
        let settings = shell.frontend.settings();
        let updates = cx.global::<updater::Updates>();
        let details = settings_feature_ui::page(
            pane,
            p,
            shell.settings_read_error.as_deref(),
            shell.frontend.settings_error(),
            (pane == Pane::Notifications).then_some(&self.notification_focus.scroll),
            {
                let composition = self.composition.clone();
                move |cx| dispatch(&composition, Event::RetrySave, cx)
            },
        );
        let details = match pane {
            Pane::General => details
                .child(settings_feature_ui::general(
                    settings,
                    p,
                    apply(&self.composition),
                ))
                .child(updater::settings_panel(
                    updates,
                    settings.automatically_check_for_updates,
                    p,
                    &self.composition,
                )),
            Pane::Account => details.child(settings_account(
                shell.frontend.backend_status(),
                shell.account.as_deref(),
                p,
                {
                    let composition = self.composition.clone();
                    move |action, cx| account::act(&composition, action, cx)
                },
                failure,
            )),
            Pane::Notifications => {
                let view = cx.entity().downgrade();
                details.child(NotificationPane(&self.notifications).render(
                    settings,
                    &shell.notification_permission,
                    &self.notification_focus.render(window, cx),
                    p,
                    move |action, cx| {
                        view.update(cx, |settings, cx| settings.notification_action(action, cx))
                            .ok();
                    },
                ))
            }
            Pane::Diagnostics => details.child(settings_feature_ui::diagnostics(
                settings,
                &shell.diagnostics,
                p,
                apply(&self.composition),
            )),
        };
        let layout = settings_feature_ui::layout(
            pane,
            details,
            p,
            &self.sidebar,
            updates.state.current(),
            cx,
        );
        root(layout, &self.focus, cx)
    }
}

fn apply(composition: &Composition) -> impl Fn(SettingsChange, &mut App) + Clone + 'static {
    let composition = composition.clone();
    move |change, cx| dispatch(&composition, Event::ChangeSettings(change), cx)
}
