//! The reviewers in the sidebar: finished reviews first, then open requests.
use crate::state::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewStatus {
    Approved,
    ChangesRequested,
    Commented,
    Dismissed,
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub id: String,
    pub name: String,
    pub is_team: bool,
    pub avatar: Option<String>,
    pub status: ReviewStatus,
    pub is_code_owner: bool,
    /// The timeline row of the review.
    pub review: Option<String>,
}

impl State {
    pub fn reviewers(&self) -> Vec<Reviewer> {
        let summary = self.summary.as_ref();
        let requests = self
            .current_requests()
            .into_iter()
            .flat_map(|page| &page.nodes);
        let requested: Vec<_> = requests
            .filter_map(|request| {
                let reviewer = request.requested_reviewer.as_ref()?;
                let is_team = reviewer.kind.as_deref() == Some("Team");
                let name = reviewer.login.clone().or_else(|| {
                    is_team.then(|| reviewer.name.clone().unwrap_or_else(|| "Team".into()))
                })?;
                Some(Reviewer {
                    id: request.id.clone(),
                    name,
                    is_team,
                    avatar: reviewer.avatar_url.clone(),
                    status: ReviewStatus::Pending,
                    is_code_owner: request.as_code_owner == Some(true),
                    review: None,
                })
            })
            .collect();
        let author = summary.and_then(|summary| summary.author.as_ref());
        let mut reviewers: Vec<Reviewer> = Vec::new();
        for row in &self.activity.rows {
            let status = match row.state.as_deref() {
                _ if row.kind != "PullRequestReview" => continue,
                Some("APPROVED") => ReviewStatus::Approved,
                Some("CHANGES_REQUESTED") => ReviewStatus::ChangesRequested,
                Some("DISMISSED") => ReviewStatus::Dismissed,
                Some("PENDING") => continue,
                _ => ReviewStatus::Commented,
            };
            let login = row
                .author
                .as_ref()
                .map_or("Deleted user", |actor| actor.login.as_str());
            let is = |other: &str| other.eq_ignore_ascii_case(login);
            // GitHub lists neither the author nor a finished review that was requested again.
            if author.is_some_and(|author| is(&author.login))
                || requested.iter().any(|row| !row.is_team && is(&row.name))
            {
                continue;
            }
            let reviewer = Reviewer {
                id: row.id.clone(),
                name: login.to_owned(),
                is_team: false,
                avatar: row
                    .author
                    .as_ref()
                    .and_then(|actor| actor.avatar_url.clone()),
                status,
                is_code_owner: false,
                review: Some(row.id.clone()),
            };
            match reviewers.iter_mut().find(|current| is(&current.name)) {
                // A later comment does not replace a decision.
                Some(current)
                    if status == ReviewStatus::Commented
                        && matches!(
                            current.status,
                            ReviewStatus::Approved | ReviewStatus::ChangesRequested
                        ) => {}
                Some(current) => *current = reviewer,
                None => reviewers.push(reviewer),
            }
        }
        reviewers.extend(requested);
        reviewers
    }
}
