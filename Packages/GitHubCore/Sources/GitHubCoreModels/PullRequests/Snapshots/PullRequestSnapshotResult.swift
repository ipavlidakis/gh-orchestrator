/// The accessible pull request snapshots and any access errors for excluded search rows.
public struct PullRequestSnapshotResult: Sendable {
    /// The accessible snapshots, grouped by repository.
    public let snapshots: [RepositoryPullRequestSnapshot]

    /// The distinct GitHub error messages for search rows that the account could not access.
    public let accessMessages: [String]

    package let dashboardAccessWarnings: [DashboardAccessWarning]

    package init(
        snapshots: [RepositoryPullRequestSnapshot], accessMessages: [String], dashboardAccessWarnings: [DashboardAccessWarning]
    ) {
        self.snapshots = snapshots
        self.accessMessages = accessMessages
        self.dashboardAccessWarnings = dashboardAccessWarnings
    }
}
