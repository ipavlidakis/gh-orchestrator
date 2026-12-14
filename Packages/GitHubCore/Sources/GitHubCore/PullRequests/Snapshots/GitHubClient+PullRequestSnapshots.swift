extension GitHubClient {
    /// Lists open pull requests with their checks and review information, grouped by repository.
    ///
    /// The ``PullRequestScope/all`` scope searches only the supplied repositories and returns an
    /// empty list if there are none. Authored and review-requested searches span all accessible
    /// repositories. The supplied query limits bound each page and its nested results.
    /// - Returns: The deduplicated results from all search pages, sorted by repository.
    /// - Throws: ``PullRequestSnapshotServiceError`` if a page fails, pagination is invalid, or
    ///   GitHub reports more than 1,000 matches. Cancellation propagates as a cancellation error.
    public func listPullRequestSnapshots(
        for repositories: [GitHubRepository],
        scope: PullRequestScope,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> [RepositoryPullRequestSnapshot] {
        try await readPullRequestSnapshots(
            for: repositories, scope: scope, queryLimits: queryLimits, acceptsForbiddenRows: false
        ).snapshots
    }

    /// Lists pull request snapshots for search rows that GitHub allows the account to access.
    ///
    /// Inspect `accessMessages` before using the result. GitHub may exclude individual rows for
    /// reasons such as an organization's IP allowlist. Other request and pagination errors throw
    /// `PullRequestSnapshotServiceError`. Cancellation propagates.
    public func listAccessiblePullRequestSnapshots(
        for repositories: [GitHubRepository],
        scope: PullRequestScope,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> PullRequestSnapshotResult {
        try await readPullRequestSnapshots(
            for: repositories, scope: scope, queryLimits: queryLimits, acceptsForbiddenRows: true
        )
    }

    private func readPullRequestSnapshots(
        for repositories: [GitHubRepository],
        scope: PullRequestScope,
        queryLimits: PullRequestSnapshotQueryLimits,
        acceptsForbiddenRows: Bool
    ) async throws -> PullRequestSnapshotResult {
        if scope == .all && repositories.isEmpty {
            return PullRequestSnapshotResult(snapshots: [], accessMessages: [])
        }
        let search = PullRequestSearchQuery(limits: queryLimits, scope: scope, repositories: repositories)
        var items: [PullRequestSnapshotItem] = []
        var seenIDs = Set<String>()
        var seenCursors = Set<String>()
        var accessMessages: [String] = []
        var seenAccessMessages = Set<String>()
        var cursor: String?

        let client: URLSessionGitHubAPIClient
        do {
            client = try await api.pinCredentials().client
        } catch {
            throw snapshotRequestError(error)
        }
        repeat {
            try Task.checkCancellation()
            let (page, errors) = try await fetchSearchPage(
                search, client: client, after: cursor, acceptsForbiddenRows: acceptsForbiddenRows
            )
            guard page.issueCount <= 1_000 else {
                throw PullRequestSnapshotServiceError.requestFailed(message: "This category exceeds GitHub's 1,000-result search limit (\(page.issueCount) matches).")
            }
            let forbiddenRows = Set(errors.compactMap(\.forbiddenSearchRow))
            guard forbiddenRows.allSatisfy({ page.nodes.indices.contains($0) && page.nodes[$0] == nil }) else {
                throw PullRequestSnapshotServiceError.invalidResponse(message: "GitHub reported access errors for unexpected search rows.")
            }
            for error in errors where seenAccessMessages.insert(error.message).inserted {
                accessMessages.append(error.message)
            }
            for (index, node) in page.nodes.enumerated() where !forbiddenRows.contains(index) {
                guard let node else {
                    throw PullRequestSnapshotServiceError.invalidResponse(message: "GitHub returned an empty search row without an access error.")
                }
                guard node.typename == "PullRequest" else { continue }
                guard let fullName = node.repository?.nameWithOwner,
                      let discovered = GitHubRepository(rawValue: fullName) else {
                    throw PullRequestSnapshotServiceError.invalidResponse(message: "Missing or invalid repository in GraphQL pull request response")
                }
                let repository = repositories.first { $0.normalizedLookupKey == discovered.normalizedLookupKey } ?? discovered
                if let item = try node.snapshot(in: repository), seenIDs.insert(item.id).inserted {
                    items.append(item)
                }
            }
            guard page.pageInfo.hasNextPage else { break }
            guard let nextCursor = page.pageInfo.endCursor, !nextCursor.isEmpty,
                  seenCursors.insert(nextCursor).inserted else {
                throw PullRequestSnapshotServiceError.invalidResponse(message: "Missing or repeated search pagination cursor")
            }
            cursor = nextCursor
        } while true

        let snapshots = Dictionary(grouping: items, by: \.repository.normalizedLookupKey).values.map { items in
            RepositoryPullRequestSnapshot(repository: items[0].repository, pullRequests: items)
        }.sorted { $0.repository.normalizedLookupKey < $1.repository.normalizedLookupKey }
        try await client.checkPinnedRead()
        return PullRequestSnapshotResult(snapshots: snapshots, accessMessages: accessMessages)
    }

    private func fetchSearchPage(
        _ search: PullRequestSearchQuery,
        client: URLSessionGitHubAPIClient,
        after cursor: String?,
        acceptsForbiddenRows: Bool
    ) async throws -> (PullRequestSearchResponseDTO.SearchResultDTO, [URLSessionGitHubAPIClient.GraphQLError]) {
        do {
            let response: (data: PullRequestSearchResponseDTO.SearchDataDTO, errors: [URLSessionGitHubAPIClient.GraphQLError]) = try await client.graphQL(
                operation: "pullRequestSearch",
                query: search.document,
                variables: search.variables(after: cursor),
                accepting: { acceptsForbiddenRows && $0.forbiddenSearchRow != nil }
            )
            return (response.data.search, response.errors)
        } catch {
            throw snapshotRequestError(error)
        }
    }

    private func snapshotRequestError(_ error: any Error) -> any Error {
        if error is CancellationError { return error }
        if let error = error as? GitHubAPIClientError {
            if case .invalidResponse(let message) = error {
                return PullRequestSnapshotServiceError.invalidResponse(message: message)
            }
            return PullRequestSnapshotServiceError.requestFailed(message: error.displayMessage, underlying: error)
        }
        return PullRequestSnapshotServiceError.requestFailed(message: error.localizedDescription)
    }
}

private extension URLSessionGitHubAPIClient.GraphQLError {
    var forbiddenSearchRow: Int? {
        guard type == "FORBIDDEN", let path, path.count == 3,
              case .field("search") = path[0],
              case .field("nodes") = path[1],
              case .index(let index) = path[2] else { return nil }
        return index
    }
}
