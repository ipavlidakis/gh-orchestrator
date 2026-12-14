import Foundation

extension PullRequestDetailService {
    /// Loads one page of changed files and the base and head revisions. Pass `nil` for the first page.
    public func diffSnapshot(_ address: PullRequestAddress, after: String? = nil) async throws -> PRDiffSnapshot {
        let result: PRDiffSnapshot = try await pullRequest(address, after: after, fields: """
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
    public func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment {
        guard !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw GitHubAPIClientError.invalidResponse(message: "Write a comment before posting.") }
        let current = try await diffRevision(address)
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
        let result: Result = try await client.graphQL(query: """
        mutation PRDiffComment($input: AddPullRequestReviewInput!) {
          addPullRequestReview(input: $input) { pullRequestReview { state comments(first: 1) { nodes { \(PullRequestGraphQLFields.reviewCommentFields) } } } }
        }
        """, variables: Variables(input: Input(pullRequestId: expected.id, commitOID: expected.headRefOid, event: "COMMENT", threads: [thread])))
        guard let review = result.addPullRequestReview?.pullRequestReview, review.state == "COMMENTED", let comment = review.comments.nodes.first else { throw missingMutation() }
        return comment
    }

    /// Loads a one-based REST page of file patches. GitHub allows up to 30 pages of 100 files.
    public func diffPatches(_ address: PullRequestAddress, page: Int) async throws -> [PRDiffPatch] {
        guard (1...30).contains(page) else { throw GitHubAPIClientError.invalidResponse(message: "GitHub limits PR file diffs to 3,000 files.") }
        return try await client.get("/repos/\(address.repository.fullName)/pulls/\(address.number)/files?per_page=\(PRDiffPatch.pageSize)&page=\(page)")
    }

    /// Loads only the pull request node ID and its current base and head commit IDs.
    public func diffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision {
        try await pullRequest(address, after: nil, fields: "id baseRefOid headRefOid")
    }

    /// Updates the viewer's viewed flag for a file after verifying the expected diff revision.
    public func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws {
        let current = try await diffRevision(address)
        guard current == expected else { throw GitHubAPIClientError.invalidResponse(message: "This PR changed on GitHub. Refresh files before marking them viewed.") }
        try Task.checkCancellation()
        struct Input: Encodable { let pullRequestId: String; let path: String }
        struct Variables: Encodable { let input: Input }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let pullRequest: PRDiffRevision? }
        let mutation = viewed ? "markFileAsViewed" : "unmarkFileAsViewed"
        let inputType = viewed ? "MarkFileAsViewedInput" : "UnmarkFileAsViewedInput"
        let result: Result = try await client.graphQL(query: """
        mutation PRFileViewed($input: \(inputType)!) {
          action: \(mutation)(input: $input) { pullRequest { id baseRefOid headRefOid } }
        }
        """, variables: Variables(input: Input(pullRequestId: expected.id, path: path)))
        guard result.action?.pullRequest == expected else { throw missingMutation() }
    }
}
