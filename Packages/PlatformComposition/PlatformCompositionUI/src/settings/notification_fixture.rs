use super::notifications;
use crate::Composition;
use gh_backend::settings::Catalog;
use gpui::App;
use notifications_feature_core::Load;

/// The state of the repository search, and of the repository it offers by name.
pub fn fixture_repository_search(composition: &Composition, cx: &mut App) -> serde_json::Value {
    let window = composition.borrow().settings;
    window
        .and_then(|window| {
            window
                .update(cx, |settings, _, _| {
                    let pane = &settings.notifications;
                    let composition = composition.borrow();
                    let saved = composition.frontend.settings();
                    let offered = pane.offered_repository(saved).map(|repo| {
                        let query = notifications::Query::Repository(repo.clone());
                        let check = match pane.catalog(&query.key()) {
                            None => "offered",
                            Some(Load::Failed(message)) => message,
                            Some(_) => "checking",
                        };
                        serde_json::json!({"name": repo.full_name(), "check": check})
                    });
                    let mut state = match pane.catalog("") {
                        None => serde_json::json!({"status": "idle"}),
                        Some(Load::Failed(message)) => {
                            serde_json::json!({"status": "failed", "message": message})
                        }
                        Some(Load::Loaded(Catalog::Repositories(rows))) => serde_json::json!({
                            "status": "loaded",
                            "count": rows.len(),
                            "matches": rows.iter().filter(|row| pane.matches_search(row))
                                .map(|row| row.id()).collect::<Vec<_>>(),
                        }),
                        Some(_) => serde_json::json!({"status": "loading"}),
                    };
                    state["offered"] = offered.into();
                    state["configured"] = saved
                        .repositories
                        .iter()
                        .map(|repo| repo.full_name())
                        .collect();
                    state["selected"] = pane.selected(saved).map(|repo| repo.full_name()).into();
                    state
                })
                .ok()
        })
        .unwrap_or_default()
}
