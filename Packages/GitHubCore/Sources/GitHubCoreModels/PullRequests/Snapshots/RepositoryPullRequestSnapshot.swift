/// A repository's open pull requests that matched the snapshot search.
public struct RepositoryPullRequestSnapshot: Equatable, Sendable {
    public let repository: GitHubRepository
    public let pullRequests: [PullRequestSnapshotItem]

    /// Creates a snapshot grouping the supplied matches under their repository.
    public init(repository: GitHubRepository, pullRequests: [PullRequestSnapshotItem]) {
        self.repository = repository
        self.pullRequests = pullRequests
    }
}
