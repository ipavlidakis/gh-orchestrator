//! The repository list, which is the whole pane where nothing can notify yet.

use super::*;

impl NotificationPane<'_> {
    /// The pane of a system that cannot notify yet: the repository list, which
    /// the dashboard reads, with a search field that the caller owns.
    pub fn render_repositories(
        &self,
        settings: &Settings,
        search: AnyElement,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        gh_design_system::column()
            .gap(px(20.))
            .child(self.repositories(settings, Some(search), controls, p, action))
            .child(label(
                "Notifications are not available on this system yet. Saved notification settings are kept.",
                typography::BODY,
                p.secondary,
            ))
    }

    pub(crate) fn repositories(
        &self,
        settings: &Settings,
        search: Option<AnyElement>,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let saved_ids: BTreeSet<_> = settings.repositories.iter().map(Repository::id).collect();
        let add = bind(action.clone(), Action::FocusSearch);
        let confirm = action.clone();
        let menu = action.clone();
        let mut repositories = group("Repositories", p)
            .children(search.map(|field| div().p_2().child(field)))
            .child(confirming_list(
                "Configured repositories".into(),
                self.1,
                30. * settings.repositories.len().clamp(1, 4) as f32,
                add,
                move |item, cx| {
                    if let Some(repo) = Repository::parse(&item.key) {
                        confirm(Action::ConfirmRemoval(repo), cx);
                    }
                },
                move |item, cx| {
                    if let Some(repo) = Repository::parse(&item.key) {
                        menu(Action::RepositoryMenu(repo), cx);
                    }
                },
                p,
                controls.cx,
            ));
        if settings.repositories.is_empty() {
            repositories = repositories.child(label(
                "Search your repositories, or enter owner/name to add another one.",
                typography::BODY,
                p.secondary,
            ));
        }
        if let Some(repo) = self.0.confirmation() {
            repositories = repositories.child(gh_design_system::card(p).child(
                gh_design_system::form_row(
                    format!("Remove {}?", repo.full_name()),
                    Some("This removes the saved notification rule and stops watching this repository.".into()),
                    gh_design_system::row()
                        .child(controls.button("cancel-remove", "Cancel", p, bind(action.clone(), Action::CancelRemoval)))
                        .child(controls.button("confirm-remove", "Remove", p, bind(action.clone(), Action::Remove(repo.clone())))),
                    p,
                ),
            ));
        }

        let query = Query::Repositories;
        if self.0.catalog(&query.key()).is_some() || !self.0.search_text().is_empty() {
            repositories = repositories.children(self.status(&query, controls, p, action.clone()));
        }
        let offered = self.0.offered_repository(settings);
        if !self.0.search_text().is_empty()
            && let Some(Load::Loaded(Catalog::Repositories(rows))) = self.0.catalog("")
        {
            let mut seen = saved_ids;
            let matches: Vec<_> = rows
                .iter()
                .filter(|repo| self.0.matches_search(repo) && seen.insert(repo.id()))
                .collect();
            if matches.is_empty() && offered.is_none() {
                repositories = repositories.child(label(
                    "No additional matching repositories. Enter owner/name to add another one.",
                    typography::BODY,
                    p.secondary,
                ));
            }
            for repo in matches {
                repositories = repositories.child(
                    setting_row(&repo.full_name(), "", p).child(
                        controls
                            .button(
                                format!("add-{}", repo.id()),
                                "Configure",
                                p,
                                bind(action.clone(), Action::Add(repo.clone())),
                            )
                            .aria_label(format!("Configure {}", repo.full_name())),
                    ),
                );
            }
        }
        if let Some(repo) = offered {
            repositories = repositories.child(self.offer(&repo, controls, p, action.clone()));
        }
        repositories
    }

    /// Offers the repository that the search text names. The app checks it before saving it.
    fn offer(
        &self,
        repo: &Repository,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let query = Query::Repository(repo.clone());
        let (subtitle, button) = match self.0.catalog(&query.key()) {
            Some(Load::Queued(_) | Load::Submitted(_)) => ("Checking GitHub…", None),
            Some(Load::WaitingForBackend(_)) => ("Waiting for GitHub to connect…", None),
            Some(Load::Failed(message)) => (message.as_str(), Some("Retry")),
            _ => ("Add this repository by name.", Some("Configure")),
        };
        let name = repo.full_name();
        let row = setting_row(&name, subtitle, p).when_some(button, |row, title| {
            row.child(
                controls
                    .button(
                        format!("add-{}", repo.id()),
                        title,
                        p,
                        bind(action, Action::Load(query.clone())),
                    )
                    .aria_label(format!("{title} {name}"))
                    .flex_none(),
            )
        });
        let id = SharedString::from(format!("status-{}", query.key()));
        match self.0.catalog(&query.key()) {
            Some(Load::Failed(_)) => live_alert(id, subtitle.to_owned(), row),
            Some(_) => live_status(id, subtitle.to_owned(), row),
            None => row,
        }
    }
}
