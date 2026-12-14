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
        if scope == .all && repositories.isEmpty { return [] }
        let search = PullRequestSearchQuery(limits: queryLimits, scope: scope, repositories: repositories)
        var items: [PullRequestSnapshotItem] = []
        var seenIDs = Set<String>()
        var seenCursors = Set<String>()
        var cursor: String?

        repeat {
            try Task.checkCancellation()
            let page = try await fetchSearchPage(search, after: cursor)
            guard page.issueCount <= 1_000 else {
                throw PullRequestSnapshotServiceError.requestFailed(message: "This category exceeds GitHub's 1,000-result search limit (\(page.issueCount) matches).")
            }
            for node in page.nodes where node.typename == "PullRequest" {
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

        return Dictionary(grouping: items, by: \.repository.normalizedLookupKey).values.map { items in
            RepositoryPullRequestSnapshot(repository: items[0].repository, pullRequests: items)
        }.sorted { $0.repository.normalizedLookupKey < $1.repository.normalizedLookupKey }
    }

    private func fetchSearchPage(
        _ search: PullRequestSearchQuery,
        after cursor: String?
    ) async throws -> PullRequestSearchResponseDTO.SearchResultDTO {
        do {
            let response: PullRequestSearchResponseDTO.SearchDataDTO = try await api.graphQL(
                query: search.document,
                variables: search.variables(after: cursor)
            )
            return response.search
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            switch error {
            case .invalidResponse(let message):
                throw PullRequestSnapshotServiceError.invalidResponse(
                    message: message
                )
            default:
                throw PullRequestSnapshotServiceError.requestFailed(
                    message: error.displayMessage,
                    underlying: error
                )
            }
        } catch {
            throw PullRequestSnapshotServiceError.requestFailed(
                message: error.localizedDescription
            )
        }
    }
}
