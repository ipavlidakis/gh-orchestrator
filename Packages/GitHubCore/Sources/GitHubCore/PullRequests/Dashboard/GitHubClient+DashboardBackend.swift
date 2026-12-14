extension GitHubClient: DashboardBackend {
    /// Loads collapsed rows using the client's shared credentials and search policy.
    public func loadDashboard(_ request: DashboardListingRequest) async throws -> DashboardListing {
        try Task.checkCancellation()
        let scope: PullRequestScope
        let repositories: [GitHubRepository]
        switch request.category {
        case .authored:
            scope = .mine
            repositories = []
        case .reviewRequested:
            scope = .reviewRequested
            repositories = []
        case .observedRepositories(let observed):
            scope = .all
            repositories = observed
        }
        let result = try await listDashboardPullRequests(
            for: repositories, scope: scope,
            queryLimits: PullRequestSnapshotQueryLimits(
                searchResultLimit: request.pageSize, reviewThreadLimit: 1,
                reviewThreadCommentLimit: 1, checkContextLimit: 1
            )
        )
        let rows = try result.snapshots.flatMap(\.pullRequests).map { snapshot in
            guard let revision = snapshot.dashboardRevision else {
                throw PullRequestSnapshotServiceError.invalidResponse(message: "Invalid pull request number in dashboard row.")
            }
            return DashboardListing.Row(snapshot, revision: DashboardRevisionReference(revision, serviceID: dashboardServiceID))
        }
        try Task.checkCancellation()
        return DashboardListing(rows: rows, accessWarnings: result.dashboardAccessWarnings)
    }

    /// Reads checks for a dashboard reference issued by this backend.
    public func loadDashboardChecks(
        for reference: DashboardRevisionReference,
        verdict: CheckRollupState,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardCheckDetails {
        try await loadDashboardChecks(for: resolve(reference), verdict: verdict, queryLimits: queryLimits)
    }

    /// Reads unresolved comments for a dashboard reference issued by this backend.
    public func loadDashboardReviewComments(
        for reference: DashboardRevisionReference,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardReviewComments {
        try await loadDashboardReviewComments(for: resolve(reference), queryLimits: queryLimits)
    }

    /// Requests a job rerun for a dashboard reference issued by this backend.
    public func rerunDashboardWorkflowJob(
        for reference: DashboardRevisionReference, runID: Int, jobID: Int
    ) async throws {
        try await rerunDashboardWorkflowJob(for: resolve(reference), runID: runID, jobID: jobID)
    }

    /// Reads Actions diagnostics for a dashboard reference issued by this backend.
    public func loadActionsCheckDetails(
        for reference: DashboardRevisionReference, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        try await loadActionsCheckDetails(for: resolve(reference), target: target)
    }

    private func resolve(_ reference: DashboardRevisionReference) throws -> DashboardPullRequestRevision {
        try Task.checkCancellation()
        guard let generation = reference.gitHubGeneration(for: dashboardServiceID) else {
            throw DashboardDetailError.changedSession
        }
        return DashboardPullRequestRevision(
            address: reference.address, headOID: reference.headOID,
            readCoordinator: ObjectIdentifier(api.reads), generation: generation
        )
    }
}
