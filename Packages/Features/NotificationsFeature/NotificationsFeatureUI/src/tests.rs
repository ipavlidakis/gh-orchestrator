use super::*;
use gh_settings::SettingsDocument;
use gpui::{Context, Render, TestAppContext, Window};
use notifications_feature_core::Workflow;

struct View {
    settings: Settings,
    pane: Pane,
    list: Entity<ListSelection>,
    focus: NotificationFocus,
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window.appearance(), false);
        let controls = self.focus.render(window, cx);
        NotificationPane(&self.pane, &self.list).render(
            &self.settings,
            &Permission::Allowed,
            &controls,
            p,
            |_, _| {},
        )
    }
}

#[gpui::test]
fn the_selected_job_workflow_looks_selected(cx: &mut TestAppContext) {
    let repo = Repository::parse("fixture/project").unwrap();
    let mut document = SettingsDocument::new();
    document.apply(gh_settings::SettingsChange::Repositories(vec![
        repo.clone(),
    ]));
    let watch = NotificationRule::edit(document.settings(), &repo, |rule| rule.enabled = true);
    document.apply(watch.unwrap());
    let settings = document.settings().clone();
    let mut pane = Pane::default();
    let query = Query::Workflows(repo);
    let id = pane.begin(&query).unwrap();
    pane.prepare_submission(&query, id, true);
    let workflows = ["Build", "Publish"].map(|name| Workflow {
        id: name.len() as i64,
        name: name.into(),
        path: String::new(),
        state: "active".into(),
        html_url: None,
        badge_url: None,
    });
    pane.finish(&query, id, Ok(Catalog::Workflows(workflows.into())));
    pane.apply(Action::ToggleJobs, &settings);
    pane.apply(Action::SelectWorkflow("publish".into()), &settings);

    let (_, cx) = cx.add_window_view(|_, cx| View {
        settings,
        pane,
        list: cx.new(|cx| ListSelection::new(Vec::new(), cx)),
        focus: NotificationFocus::default(),
    });
    cx.run_until_parked();

    assert!(cx.debug_bounds("selected-jobs-publish").is_some());
    assert!(cx.debug_bounds("selected-jobs-build").is_none());
}
