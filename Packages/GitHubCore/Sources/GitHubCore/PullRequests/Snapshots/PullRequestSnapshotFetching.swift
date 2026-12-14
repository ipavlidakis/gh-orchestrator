/// An interface for discovering open pull requests and grouping them by repository.
public protocol PullRequestSnapshotFetching: Sendable {
    /// Loads every search page and returns the matching pull requests grouped by repository.
    ///
    /// Use `repositories` to restrict the ``PullRequestScope/all`` search. Authored and review-requested
    /// searches span all repositories accessible to the viewer.
    func fetchRepositorySnapshots(
        for repositories: [GitHubRepository],
        scope: PullRequestScope,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> [RepositoryPullRequestSnapshot]
}
