import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Loads the base and head revisions with one page of changed-file metadata.
    ///
    /// Omit `after` for the first page, then use the cursor from the preceding page.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or the returned cursor is invalid.
    public func pullRequestDiff(_ address: PullRequestAddress, after: String? = nil) async throws -> PRDiffSnapshot {
        let result: PRDiffSnapshot = try await fetchPullRequest(address, after: after, operation: "pullRequestDiffCatalog", fields: """
        id baseRefOid headRefOid changedFiles
        files(first: 100, after: $after) {
          pageInfo { hasNextPage endCursor }
          nodes { path additions deletions changeType viewerViewedState }
        }
        """)
        _ = try result.files.pageInfo.nextCursor(after: after)
        return result
    }

    /// Posts a review comment on a line or range after verifying the expected diff revision.
    ///
    /// Use coordinates and a revision from the same diff and supply a nonblank Markdown body.
    /// - Returns: The comment confirmed by GitHub.
    /// - Throws: ``GitHubAPIClientError`` if the revision changed, the body is blank,
    ///   or GitHub rejects or fails to confirm the comment.
    public func addPullRequestLineComment(
        _ address: PullRequestAddress,
        selection: PRDiffLineSelection,
        body: String,
        expected: PRDiffRevision
    ) async throws -> PRComment {
        let pinned = try await pinnedForPullRequestWrite()
        guard !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw GitHubAPIClientError.invalidResponse(message: "Write a comment before posting.") }
        let current = try await pinned.pullRequestDiffWritePreflight(address)
        guard current == expected else { throw GitHubAPIClientError.invalidResponse(message: "This PR changed on GitHub. Refresh the diff before posting a line comment.") }
        try Task.checkCancellation()
        struct Thread: Encodable { let path: String; let line: Int; let side: PRDiffLineSelection.Side; let startLine: Int?; let startSide: PRDiffLineSelection.Side?; let body: String }
        struct Input: Encodable { let pullRequestId: String; let commitOID: String; let event: String; let threads: [Thread] }
        struct Variables: Encodable { let input: Input }
        struct Result: Decodable { let addPullRequestReview: Payload? }
        struct Payload: Decodable { let pullRequestReview: Review? }
        struct Review: Decodable { let state: String; let comments: Comments }
        struct Comments: Decodable { let nodes: [PRComment] }
        let thread = Thread(path: selection.path, line: selection.end, side: selection.endSide, startLine: selection.isRange ? selection.start : nil, startSide: selection.isRange ? selection.startSide : nil, body: body)
        let result: Result = try await pinned.mutatePullRequest(operation: "addPullRequestLineComment", query: """
        mutation PRDiffComment($input: AddPullRequestReviewInput!) {
          addPullRequestReview(input: $input) { pullRequestReview { state comments(first: 1) { nodes { \(PullRequestGraphQLFields.reviewCommentFields) } } } }
        }
        """, variables: Variables(input: Input(pullRequestId: expected.id, commitOID: expected.headRefOid, event: "COMMENT", threads: [thread])))
        guard let review = result.addPullRequestReview?.pullRequestReview, review.state == "COMMENTED", let comment = review.comments.nodes.first else { throw missingPullRequestMutation() }
        return comment
    }

    /// Loads a one-based REST page of up to 100 file patches.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or `page` is outside 1 through 30.
    public func pullRequestDiffPatches(_ address: PullRequestAddress, page: Int) async throws -> [PRDiffPatch] {
        guard (1...30).contains(page) else { throw GitHubAPIClientError.invalidResponse(message: "GitHub limits PR file diffs to 3,000 files.") }
        return try await api.get(
            "/repos/\(address.repository.fullName)/pulls/\(address.number)/files?per_page=\(PRDiffPatch.pageSize)&page=\(page)",
            operation: "pullRequestDiffPatches"
        )
    }

    /// Loads only the pull request node ID and its current base and head commit IDs.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or the pull request is inaccessible.
    public func pullRequestDiffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision {
        try await fetchPullRequest(address, after: nil, operation: "pullRequestDiffRevision", fields: "id baseRefOid headRefOid")
    }

    /// Updates the viewer's viewed flag for a changed file.
    ///
    /// Supply the path and revision from the same diff.
    /// - Throws: ``GitHubAPIClientError`` if the revision changed or GitHub rejects or fails
    ///   to confirm the update.
    public func setPullRequestFileViewed(
        _ address: PullRequestAddress,
        path: String,
        viewed: Bool,
        expected: PRDiffRevision
    ) async throws {
        let pinned = try await pinnedForPullRequestWrite()
        let current = try await pinned.pullRequestDiffWritePreflight(address)
        guard current == expected else { throw GitHubAPIClientError.invalidResponse(message: "This PR changed on GitHub. Refresh files before marking them viewed.") }
        try Task.checkCancellation()
        struct Input: Encodable { let pullRequestId: String; let path: String }
        struct Variables: Encodable { let input: Input }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let pullRequest: PRDiffRevision? }
        let mutation = viewed ? "markFileAsViewed" : "unmarkFileAsViewed"
        let inputType = viewed ? "MarkFileAsViewedInput" : "UnmarkFileAsViewedInput"
        let result: Result = try await pinned.mutatePullRequest(operation: "setPullRequestFileViewed", query: """
        mutation PRFileViewed($input: \(inputType)!) {
          action: \(mutation)(input: $input) { pullRequest { id baseRefOid headRefOid } }
        }
        """, variables: Variables(input: Input(pullRequestId: expected.id, path: path)))
        guard result.action?.pullRequest == expected else { throw missingPullRequestMutation() }
    }

    private func pullRequestDiffWritePreflight(_ address: PullRequestAddress) async throws -> PRDiffRevision {
        let operation = "pullRequestDiffWritePreflight"
        await invalidatePullRequestPreflight(address, operation: operation)
        return try await fetchPullRequest(address, after: nil, operation: operation, fields: "id baseRefOid headRefOid")
    }
}
