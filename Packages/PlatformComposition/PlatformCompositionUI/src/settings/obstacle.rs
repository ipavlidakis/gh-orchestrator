use super::{Pane, Settings};
use crate::platform;
use gpui::Context;

impl Settings {
    /// Asks the system, off the UI thread, what stops its notices.
    pub(super) fn ask_obstacle(&mut self, cx: &mut Context<Self>) {
        if platform::shell().native_features() || self.navigation.selected() != Pane::Notifications
        {
            return;
        }
        let probe = platform::shell().notification_probe();
        let answer = cx.background_executor().spawn(async move { probe() });
        cx.spawn(async move |view, cx| {
            let obstacle = answer.await;
            let _ = view.update(cx, |settings, cx| {
                settings.obstacle = obstacle;
                cx.notify();
            });
        })
        .detach();
    }
}
