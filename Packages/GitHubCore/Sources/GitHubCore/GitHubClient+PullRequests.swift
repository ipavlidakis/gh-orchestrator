public extension GitHubClient {
    var pullRequests: PullRequestDetailService {
        PullRequestDetailService(client: api)
    }

    var pullRequestSnapshots: GHPullRequestSnapshotService {
        GHPullRequestSnapshotService(client: api)
    }
}
