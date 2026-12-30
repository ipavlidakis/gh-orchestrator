//! The pane where the app draws all of it: what stops the notices, the repositories and
//! the rule of the selected one.

use super::*;
use gh_platform::NotificationObstacle;
use notifications_feature_core::too_many_rules;

impl NotificationPane<'_> {
    pub fn render_drawn(
        self,
        settings: &Settings,
        search: AnyElement,
        obstacle: Option<NotificationObstacle>,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let mut notes = Vec::new();
        match obstacle {
            Some(NotificationObstacle::Off) => notes.push(note(
                "notifications-off",
                "Notifications are off",
                "Turn on notifications for GHOrchestrator in Windows Settings.",
                Some(
                    controls
                        .button(
                            "notification-settings",
                            "Open Windows Settings",
                            p,
                            bind(action.clone(), Action::SystemSettings),
                        )
                        .flex_none()
                        .into_any_element(),
                ),
                p,
            )),
            Some(NotificationObstacle::NoService) => notes.push(note(
                "no-notification-service",
                "No notification service",
                "Nothing on this session shows notifications. Start the notification service \
                 of your desktop.",
                None,
                p,
            )),
            None => {}
        }
        if too_many_rules(settings) {
            notes.push(note(
                "too-many-rules",
                "No repository notifies",
                "Notifications work for at most 16 watched repositories. Stop watching some.",
                None,
                p,
            ));
        }
        let repositories = self.repositories(settings, Some(search), controls, p, action.clone());
        gh_design_system::column()
            .gap(px(20.))
            .when(!notes.is_empty(), |page| {
                page.child(group("Notifications", p).children(notes))
            })
            .child(repositories)
            .when_some(self.0.selected(settings), |page, repo| {
                page.child(self.rule(
                    repo,
                    &NotificationRule::for_repository(settings, repo),
                    controls,
                    p,
                    action,
                ))
            })
    }
}

fn note(
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    button: Option<AnyElement>,
    p: Palette,
) -> Div {
    let row = setting_row(title, subtitle, p).when_some(button, |row, button| row.child(button));
    live_alert(id, format!("{title}. {subtitle}"), row)
}
