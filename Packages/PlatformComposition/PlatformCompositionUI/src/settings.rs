#[cfg(feature = "render-fixture")]
mod notification_fixture;
mod notification_host;
pub(crate) mod notifications;
mod obstacle;
#[cfg(feature = "render-fixture")]
pub use notification_fixture::fixture_repository_search;
#[cfg(target_os = "macos")]
pub use notification_host::notification_event;
pub use notification_host::notification_session_changed;
#[cfg(feature = "render-fixture")]
pub use notification_host::{fixture_catalog_failure, fixture_scroll, fixture_select};

use crate::shell::SettingsSidebar;
use crate::{Composition, backend, dispatch, failure::failure, platform, updater};
use account_feature_ui::settings_account;
use gh_design_system::{
    GpuiControls, ListItem, ListSelection, TextFieldHandle, TextFieldKind, TextFieldModel,
    TextFieldPort, focus_first, root,
};
use gh_platform::NotificationObstacle;
use gpui::{App, Context, Entity, FocusHandle, Window, prelude::*};
use notifications_feature_ui::{NotificationFocus, NotificationPane};
use platform_composition_core::{frontend::Event, settings::SettingsChange};
use settings_feature_core::{Navigation, Pane};
use std::path::PathBuf;

pub struct Settings {
    composition: Composition,
    navigation: Navigation,
    focus: FocusHandle,
    sidebar: Option<Box<dyn SettingsSidebar>>,
    notifications: notifications::Pane,
    repository_list: Entity<ListSelection>,
    notification_focus: NotificationFocus,
    notification_generation: u64,
    removal_ticket: Option<u64>,
    support_export_pending: bool,
    support_export_failed: bool,
    /// Why the system shows no notice, where the app asks it.
    obstacle: Option<NotificationObstacle>,
    /// The repository search of a system without a native toolbar.
    search: Option<Box<dyn TextFieldHandle>>,
    /// The login item as the system reports it. `None` where it is not read.
    login: Option<bool>,
    login_error: Option<&'static str>,
    /// The tabs of the drawn sidebar. Only the selected one is a Tab stop.
    tabs: [FocusHandle; 4],
}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, composition: Composition) -> Self {
        let repository_list = cx.new(|cx| ListSelection::new(Vec::new(), cx));
        cx.observe(&repository_list, |view, selection, cx| {
            let composition = view.composition.borrow();
            let settings = composition.frontend.settings();
            let Some(item) = selection.read(cx).selected_item() else {
                return;
            };
            let repository = settings
                .repositories
                .iter()
                .find(|repo| repo.id() == item.key.as_ref());
            let selection = repository
                .filter(|repo| view.notifications.selected(settings) != Some(*repo))
                .cloned();
            drop(composition);
            if let Some(repository) = selection {
                view.notification_action(notifications::Action::Select(repository), cx);
            }
        })
        .detach();
        let search = (!platform::shell().native_features())
            .then(|| mount_search(window, cx))
            .flatten();
        // The person can come back from the settings of the system.
        cx.observe_window_activation(window, |view: &mut Self, window, cx| {
            if window.is_window_active() {
                view.ask_obstacle(cx);
            }
        })
        .detach();
        let mut settings = Self {
            composition,
            navigation: Navigation::default(),
            focus: cx.focus_handle(),
            sidebar: platform::shell().settings_sidebar(window, cx),
            repository_list,
            notifications: notifications::Pane::default(),
            notification_focus: NotificationFocus::default(),
            notification_generation: 0,
            removal_ticket: None,
            support_export_pending: false,
            support_export_failed: false,
            obstacle: None,
            search,
            login: None,
            login_error: None,
            tabs: std::array::from_fn(|_| cx.focus_handle()),
        };
        settings.read_login();
        settings
    }

    pub fn read_login(&mut self) {
        match platform::login_state() {
            Some(Ok(enabled)) => {
                self.login = Some(enabled);
                self.login_error = None;
            }
            Some(Err(_)) => {
                self.login = None;
                self.login_error = Some(settings_feature_ui::LOGIN_UNREADABLE);
            }
            None => {}
        }
    }

    /// Changes the login item and reports what the system then says.
    fn change_login(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let saved = self.composition.borrow().frontend.settings().start_at_login;
        dispatch(
            &self.composition,
            Event::ChangeSettings(SettingsChange::StartAtLogin(enabled)),
            cx,
        );
        if platform::login_state().is_some() {
            // The dispatch changes the system only with the saved value.
            if saved == enabled {
                platform::set_login(enabled);
            }
            self.read_login();
            if self.login.is_some_and(|now| now != enabled) {
                self.login_error = Some(settings_feature_ui::LOGIN_FAILED);
            }
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    pub fn show_general(&mut self, cx: &mut Context<Self>) {
        self.select_pane(Pane::General, cx);
    }

    fn save_support_report(&mut self, cx: &mut Context<Self>) {
        if self.support_export_pending {
            return;
        }
        self.support_export_pending = true;
        self.support_export_failed = false;
        cx.notify();

        let report = {
            let shell = self.composition.borrow();
            let updates = cx.global::<updater::Updates>();
            gh_backend::support::support_report(
                updates.state.current(),
                &updates.build,
                &shell.app_timeline,
                &shell.diagnostics,
            )
        };
        let directory = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let selection = cx.prompt_for_new_path(&directory, Some("GHOrchestrator-diagnostics.txt"));
        let background = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let failed = match selection.await {
                Ok(Ok(Some(path))) => {
                    background
                        .spawn(async move { std::fs::write(path, report).is_err() })
                        .await
                }
                Ok(Ok(None)) => false,
                _ => true,
            };
            let _ = view.update(cx, |settings, cx| {
                settings.support_export_pending = false;
                settings.support_export_failed = failed;
                cx.notify();
            });
        })
        .detach();
    }
}

impl gpui::Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = platform::palette(window);
        if self.navigation.selected() == Pane::Notifications {
            let composition = self.composition.borrow();
            let settings = composition.frontend.settings();
            let items = settings
                .repositories
                .iter()
                .map(|repo| ListItem {
                    key: repo.id().into(),
                    label: repo.full_name().into(),
                    symbol: Some("folder"),
                })
                .collect();
            let index = self
                .notifications
                .selected(settings)
                .and_then(|repo| settings.repositories.iter().position(|saved| saved == repo));
            self.repository_list.update(cx, |list, cx| {
                list.replace_items(items, cx);
                if let Some(index) = index.filter(|index| list.selected() != Some(*index)) {
                    list.select(index, cx);
                }
            });
        }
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
                    settings_feature_ui::General {
                        mac: platform::shell().native_features(),
                        login: self.login,
                        login_error: self.login_error,
                    },
                    p,
                    {
                        let apply = apply(&self.composition);
                        let view = cx.entity().downgrade();
                        move |change, cx: &mut App| match change {
                            SettingsChange::StartAtLogin(on) => {
                                // The page borrows the composition while it builds, not now.
                                view.update(cx, |settings, cx| settings.change_login(on, cx))
                                    .ok();
                            }
                            change => apply(change, cx),
                        }
                    },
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
                shell.cli_failure,
                p,
                {
                    let composition = self.composition.clone();
                    move |cx| backend::reconnect(&composition, cx)
                },
                failure,
            )),
            Pane::Notifications => {
                let view = cx.entity().downgrade();
                let action = move |action, cx: &mut App| {
                    view.update(cx, |settings, cx| settings.notification_action(action, cx))
                        .ok();
                };
                let content = NotificationPane(&self.notifications, &self.repository_list);
                let controls = self.notification_focus.render(window, cx);
                details.child(match &self.search {
                    Some(search) => content.render_drawn(
                        settings,
                        search.view(),
                        self.obstacle,
                        &controls,
                        p,
                        action,
                    ),
                    None => content.render(
                        settings,
                        &shell.notification_permission,
                        &controls,
                        p,
                        action,
                    ),
                })
            }
            Pane::Diagnostics => {
                let view = cx.entity().downgrade();
                details.child(settings_feature_ui::diagnostics(
                    settings,
                    &shell.diagnostics,
                    p,
                    apply(&self.composition),
                    move |cx| {
                        let _ = view.update(cx, |settings, cx| settings.save_support_report(cx));
                    },
                    |_| {
                        platform::open_url(
                            "https://github.com/ipavlidakis/gh-orchestrator/issues/new",
                        )
                    },
                    self.support_export_failed,
                ))
            }
        };
        let sidebar = match &self.sidebar {
            Some(sidebar) => {
                let index = Pane::ALL
                    .iter()
                    .position(|item| *item == pane)
                    .expect("Settings pane");
                sidebar.update(index as isize, updates.state.current());
                Some(
                    gpui::div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(sidebar.view())
                        .into_any_element(),
                )
            }
            None => (!platform::shell().native_features()).then(|| {
                let view = cx.entity().downgrade();
                let tabs = settings_feature_ui::sidebar(pane, p, &self.tabs, move |pane, cx| {
                    view.update(cx, |settings, cx| settings.select_pane(pane, cx))
                        .ok();
                });
                gh_design_system::column()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(tabs)
                    .child(settings_feature_ui::sidebar_footer(
                        updates.state.current(),
                        p,
                    ))
                    .into_any_element()
            }),
        };
        let window_buttons = platform::shell().native_features();
        let layout = settings_feature_ui::layout(pane, details, p, sidebar, window_buttons);
        let page = root(layout, &self.focus, cx).into_any_element();
        platform::frame(page, &crate::AppWindow::Settings, window)
    }
}

fn mount_search(
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Option<Box<dyn TextFieldHandle>> {
    let view = cx.entity().downgrade();
    let model = TextFieldModel {
        kind: TextFieldKind::Search,
        label: "Search repositories".into(),
        placeholder: "Search repositories or enter owner/name".into(),
        value: String::new(),
    };
    let edited = move |value: String| {
        let view = view.clone();
        platform::later(move |cx| {
            view.update(cx, |settings, cx| settings.search_repositories(&value, cx))
                .ok();
        });
    };
    GpuiControls.mount_text_field(&model, Box::new(edited), window, cx)
}

fn apply(composition: &Composition) -> impl Fn(SettingsChange, &mut App) + Clone + 'static {
    let composition = composition.clone();
    move |change, cx| dispatch(&composition, Event::ChangeSettings(change), cx)
}

// A macOS test cannot link the drawn view: the app has the Swift symbols.
#[cfg(all(test, not(target_os = "macos")))]
mod tests;
