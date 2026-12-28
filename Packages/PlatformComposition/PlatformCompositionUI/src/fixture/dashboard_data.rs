//! Synthetic repositories and pull requests for the panel.
use super::*;

fn repository(name: &str) -> Repository {
    Repository::new("octo-labs", name).expect("fixture repository")
}

pub(super) fn snapshot(scope: DashboardScope) -> DashboardSnapshot {
    let mut rows = rows(scope.category);
    if std::env::var_os("GHO_FRONTEND_DASHBOARD_LONG_LIST").is_some() {
        rows.extend((100..124).map(|number| {
            pull_request(
                "workbench",
                number,
                &format!("Synthetic scroll row {number}"),
                "fixture-maintainer",
                CheckVerdict::Passed,
                ReviewVerdict::Approved,
                24,
            )
        }));
    }
    dashboard_warning::with_warnings(rows)
}

fn rows(category: Category) -> Vec<DashboardRow> {
    match category {
        Category::AllOpen => [Category::Authored, Category::ReviewRequested]
            .into_iter()
            .flat_map(rows)
            .collect(),
        Category::Authored => vec![
            pull_request(
                "workbench",
                42,
                "Cache branch metadata for offline review",
                "fixture-maintainer",
                CheckVerdict::Failed,
                ReviewVerdict::Required,
                11,
            ),
            pull_request(
                "desktop-kit",
                17,
                "Respect system appearance for settings",
                "fixture-maintainer",
                CheckVerdict::Passed,
                ReviewVerdict::Approved,
                24,
            ),
        ],
        Category::ReviewRequested => vec![
            pull_request(
                "workbench",
                56,
                "Improve failed-check context in the dashboard",
                "fixture-contributor",
                CheckVerdict::Failed,
                ReviewVerdict::Required,
                7,
            ),
            pull_request(
                "workbench",
                54,
                "Simplify the release artifact inventory",
                "fixture-reviewer",
                CheckVerdict::Pending,
                ReviewVerdict::Required,
                32,
            ),
        ],
    }
}

fn fixture_label(name: &str, color: u32) -> PullRequestLabel {
    PullRequestLabel {
        name: name.into(),
        color,
    }
}

fn pull_request(
    repo: &str,
    number: u64,
    title: &str,
    author: &str,
    verdict: CheckVerdict,
    review: ReviewVerdict,
    age: i64,
) -> DashboardRow {
    let time = now_ms();
    DashboardRow {
        address: PullRequestAddress {
            repository: repository(repo),
            number,
        },
        title: title.into(),
        url: format!("https://github.com/octo-labs/{repo}/pull/{number}"),
        author: Some(author.into()),
        is_draft: number == 54,
        created_at_ms: Some(time - (age + 600) * 60_000),
        updated_at_ms: Some(time - age * 60_000),
        review,
        mergeability: Mergeability::Mergeable,
        verdict,
        tally: (verdict != CheckVerdict::Withheld).then_some(CheckTally {
            passed: if verdict == CheckVerdict::Passed {
                18
            } else {
                16
            },
            total: 18,
        }),
        comments: (number % 5) as u32,
        labels: match number {
            42 => vec![
                fixture_label("bug", 0xd73a4a),
                fixture_label("enhancement", 0xa2eeef),
            ],
            54 => vec![fixture_label("documentation", 0x0075ca)],
            _ => Vec::new(),
        },
        reference: Some(DashboardReference([number as u8; 16])),
    }
}
