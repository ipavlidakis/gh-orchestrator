public extension GitHubClient {
    /// Performs reads and writes for an individual pull request.
    var pullRequests: PullRequestDetailService {
        PullRequestDetailService(client: api)
    }

    /// Lists pull requests with the checks and review information requested by the caller.
    var pullRequestSnapshots: GHPullRequestSnapshotService {
        GHPullRequestSnapshotService(client: api)
    }
}
