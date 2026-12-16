import GitHubCoreModels
extension GitHubClient {
    /// Searches users assignable in the pull request's repository and returns one page of results.
    ///
    /// Omit `after` for a new search, then use the cursor from the preceding page.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or the returned cursor is invalid.
    public func searchPullRequestReviewers(
        _ address: PullRequestAddress,
        query: String,
        after: String? = nil
    ) async throws -> PRConnection<PRReviewer> {
        struct Variables: Encodable { let owner: String; let name: String; let query: String; let after: String? }
        struct Result: Decodable { let repository: Repository? }
        struct Repository: Decodable { let assignableUsers: PRConnection<PRReviewer> }
        let result: Result = try await api.graphQL(operation: "findPullRequestReviewers", query: """
        query PRReviewers($owner: String!, $name: String!, $query: String!, $after: String) {
          repository(owner: $owner, name: $name) {
            assignableUsers(first: 30, query: $query, after: $after) {
              nodes { \(PullRequestGraphQLFields.reviewerFields) } pageInfo { hasNextPage endCursor }
            }
          }
        }
        """, variables: Variables(owner: address.repository.owner, name: address.repository.name, query: query, after: after))
        guard let page = result.repository?.assignableUsers else { throw missingPullRequest() }
        _ = try page.pageInfo.nextCursor(after: after)
        return page
    }

    /// Adds individual review requests while preserving existing user and team requests.
    ///
    /// Supply a nonempty collection of distinct user GraphQL node IDs.
    /// - Returns: The updated review requests returned by GitHub.
    /// - Throws: ``GitHubAPIClientError`` if IDs are invalid, the viewer lacks permission,
    ///   or GitHub rejects or fails to confirm the mutation.
    public func requestPullRequestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        let pinned = try await pinnedForPullRequestWrite()
        guard !userIDs.isEmpty, userIDs.allSatisfy({ !$0.isEmpty }), Set(userIDs).count == userIDs.count else {
            throw GitHubAPIClientError.invalidResponse(message: "Select reviewers before requesting a review.")
        }
        let current = try await pinned.pullRequestWritePreflight(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot request reviewers for this pull request. Check your repository access on GitHub.")
        }
        let alreadyRequested = Set(current.reviewRequests?.nodes.compactMap { $0.requestedReviewer?.id } ?? [])
        let missing = userIDs.filter { !alreadyRequested.contains($0) }
        if missing.isEmpty, let requests = current.reviewRequests {
            return PRReviewersUpdate(id: id, reviewRequests: requests)
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let users: [String] }
        struct Result: Decodable { let requestReviews: Payload? }
        struct Payload: Decodable { let pullRequest: PRReviewersUpdate? }
        let result: Result = try await pinned.mutatePullRequest(operation: "requestPullRequestReviewers", query: """
        mutation PRRequestReviewers($id: ID!, $users: [ID!]!) {
          requestReviews(input: {pullRequestId: $id, userIds: $users, union: true}) {
            pullRequest { id \(PullRequestGraphQLFields.reviewRequestsFields) }
          }
        }
        """, variables: Variables(id: id, users: missing))
        guard let updated = result.requestReviews?.pullRequest, updated.id == id else { throw missingPullRequestMutation() }
        return updated
    }
}
