extension PullRequestDetailService {
    /// Searches users assignable in the pull request's repository and returns one page of results.
    public func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer> {
        struct Variables: Encodable { let owner: String; let name: String; let query: String; let after: String? }
        struct Result: Decodable { let repository: Repository? }
        struct Repository: Decodable { let assignableUsers: PRConnection<PRReviewer> }
        let result: Result = try await client.graphQL(query: """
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
    public func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate {
        guard !userIDs.isEmpty, userIDs.allSatisfy({ !$0.isEmpty }), Set(userIDs).count == userIDs.count else {
            throw GitHubAPIClientError.invalidResponse(message: "Select reviewers before requesting a review.")
        }
        let current = try await summary(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot request reviewers for this pull request. Check your repository access on GitHub.")
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let users: [String] }
        struct Result: Decodable { let requestReviews: Payload? }
        struct Payload: Decodable { let pullRequest: PRReviewersUpdate? }
        let result: Result = try await client.graphQL(query: """
        mutation PRRequestReviewers($id: ID!, $users: [ID!]!) {
          requestReviews(input: {pullRequestId: $id, userIds: $users, union: true}) {
            pullRequest { id \(PullRequestGraphQLFields.reviewRequestsFields) }
          }
        }
        """, variables: Variables(id: id, users: userIDs))
        guard let updated = result.requestReviews?.pullRequest, updated.id == id else { throw missingMutation() }
        return updated
    }
}
