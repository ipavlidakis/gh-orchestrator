import GitHubCoreModels

extension DashboardListingRequest {
    var searchQuery: PullRequestSearchQuery {
        let scope: PullRequestScope
        let repositories: [GitHubRepository]
        switch category {
        case .authored: (scope, repositories) = (.mine, [])
        case .reviewRequested: (scope, repositories) = (.reviewRequested, [])
        case .observedRepositories(let observed): (scope, repositories) = (.all, observed)
        }
        return PullRequestSearchQuery(
            limits: .init(searchResultLimit: pageSize, reviewThreadLimit: 1, reviewThreadCommentLimit: 1, checkContextLimit: 1),
            scope: scope, repositories: repositories, includesDashboardVerdict: true
        )
    }
}
