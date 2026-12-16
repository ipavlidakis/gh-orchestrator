import GitHubCoreModels
extension GitHubClient {
    /// Runs the offline projector after each authenticated search page. The engine returns the selected
    /// rows and whether to follow the page cursor. The host issues revisions under the original lease.
    @_spi(DashboardInterop)
    public func loadDashboard(
        _ request: DashboardListingRequest,
        projecting project: (DashboardSearchPage) throws -> (rows: [DashboardSearchPage.Selection], continuePaging: Bool)
    ) async throws -> DashboardListing {
        try Task.checkCancellation()
        let search = request.searchQuery
        if search.scope == .all && search.repositories.isEmpty {
            return DashboardListing(rows: [], accessWarnings: [])
        }

        let pinned: (client: URLSessionGitHubAPIClient, generation: UInt64)
        do {
            pinned = try await api.pinCredentials()
        } catch {
            throw snapshotRequestError(error)
        }

        var cursor: String?
        var rows: [DashboardListing.Row] = []
        var warnings: [DashboardAccessWarning] = []
        var pageIndex = 0
        repeat {
            try Task.checkCancellation()
            let (page, errors) = try await fetchSearchPage(
                search, client: pinned.client, after: cursor, acceptsForbiddenRows: true
            )
            try await pinned.client.checkCurrentCredentialSession()
            let denied = Set(errors.compactMap(\.forbiddenSearchRow))
            let fields = errors.compactMap(\.unavailableDashboardField)
            let checksWithheld = Set(fields.map(\.index))
            let headWithheld = Set(fields.filter { $0.field == .headOID }.map(\.index))
            let inputs = page.nodes.enumerated().map { index, node in
                let repository = node?.repository.flatMap { GitHubRepository(rawValue: $0.nameWithOwner) }
                let requested = search.repositories.first { $0.normalizedLookupKey == repository?.normalizedLookupKey }
                return DashboardSearchPage.Row(
                    node: node, repository: requested ?? repository, isForbidden: denied.contains(index),
                    isHeadWithheld: headWithheld.contains(index), areChecksWithheld: checksWithheld.contains(index)
                )
            }
            let projected = try project(.init(
                rows: inputs, issueCount: page.issueCount, hasNextPage: page.pageInfo.hasNextPage,
                endCursor: page.pageInfo.endCursor,
                hasOutOfBoundsDenial: denied.contains { !inputs.indices.contains($0) }
            ))
            try Task.checkCancellation()
            for selection in projected.rows {
                guard inputs.indices.contains(selection.index) else { throw invalidProjection() }
                let input = inputs[selection.index]
                guard let address = input.address, let node = input.node,
                      let title = node.title, let url = node.url, let draft = node.isDraft,
                      let updated = node.updatedAt else { throw invalidProjection() }
                let revision = DashboardPullRequestRevision(
                    address: address, headOID: selection.retainHead ? node.headRefOid : nil,
                    readCoordinator: ObjectIdentifier(pinned.client.reads), generation: pinned.generation
                )
                rows.append(.init(
                    revision: DashboardRevisionReference(revision, serviceID: dashboardServiceID),
                    title: title, url: url, authorLogin: node.author?.login, isDraft: draft,
                    createdAt: node.createdAt, updatedAt: updated, reviewStatus: selection.review,
                    mergeable: selection.mergeable, checkRollupState: selection.checks
                ))
            }
            for error in errors {
                if let index = error.forbiddenSearchRow {
                    warnings.append(.init(scope: .searchRow(page: pageIndex, index: index), message: error.message))
                } else if let (index, field) = error.unavailableDashboardField {
                    let address = inputs.indices.contains(index) ? inputs[index].address : nil
                    warnings.append(.init(
                        scope: .field(page: pageIndex, index: index, address: address, field: field), message: error.message
                    ))
                }
            }
            guard projected.continuePaging else { break }
            guard let next = page.pageInfo.endCursor, !next.isEmpty else { throw invalidProjection() }
            cursor = next
            pageIndex += 1
        } while true

        let groups = Dictionary(grouping: rows) { $0.revision.address.repository.normalizedLookupKey }
        let sorted = groups.keys.sorted().flatMap { groups[$0] ?? [] }
        try await pinned.client.checkCurrentCredentialSession()
        return DashboardListing(rows: sorted, accessWarnings: warnings)
    }

    private func invalidProjection() -> PullRequestSnapshotServiceError {
        .invalidResponse(message: "Invalid projected dashboard search row or cursor.")
    }
}
