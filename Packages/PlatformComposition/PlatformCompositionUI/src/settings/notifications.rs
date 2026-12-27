pub use notifications_feature_core::{Action, Pane, Permission, Query};
#[cfg(feature = "render-fixture")]
use notifications_feature_core::{Catalog, Workflow};
#[cfg(feature = "render-fixture")]
use platform_composition_core::settings::Repository;
#[cfg(feature = "render-fixture")]
pub fn fixture_catalog(query: &Query) -> Catalog {
    match query {
        Query::Repositories => Catalog::Repositories(vec![
            Repository::parse("fixture/project").unwrap(),
            Repository::parse("fixture/tools").unwrap(),
        ]),
        Query::Repository(repo) => Catalog::Repository(repo.clone()),
        Query::Workflows(_) => Catalog::Workflows(vec![
            Workflow {
                id: 101,
                name: "Build and test".into(),
                path: ".github/workflows/test.yml".into(),
                state: "active".into(),
                html_url: None,
                badge_url: None,
            },
            Workflow {
                id: 102,
                name: "Publish artifacts".into(),
                path: ".github/workflows/publish.yml".into(),
                state: "active".into(),
                html_url: None,
                badge_url: None,
            },
        ]),
        Query::Jobs(_, _) => Catalog::Jobs(vec!["Compile".into(), "Unit tests".into()]),
    }
}
