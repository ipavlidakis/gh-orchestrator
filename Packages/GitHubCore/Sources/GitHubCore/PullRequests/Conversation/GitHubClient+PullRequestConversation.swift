import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Loads a page of supported timeline events, including comments, reviews, and commits.
    ///
    /// Omit `after` for the first page, then use the cursor from the preceding page.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or the returned cursor is invalid.
    public func pullRequestActivity(_ address: PullRequestAddress, after: String? = nil) async throws -> PRConnection<PRActivity> {
        let result: ActivityResult = try await fetchPullRequest(address, after: after, operation: "pullRequestActivity", fields: """
        timelineItems(first: 50, after: $after, itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW, PULL_REQUEST_COMMIT, MERGED_EVENT, CLOSED_EVENT, REOPENED_EVENT, READY_FOR_REVIEW_EVENT, CONVERT_TO_DRAFT_EVENT]) {
          pageInfo { hasNextPage endCursor }
          nodes {
            __typename
          ... on IssueComment { \(PullRequestGraphQLFields.issueCommentFields) }
            ... on PullRequestReview { \(PullRequestGraphQLFields.commentFields) submittedAt state comments { totalCount } }
            ... on PullRequestCommit { commit { oid messageHeadline committedDate url author { name avatarUrl(size: 56) user { login avatarUrl(size: 56) url } } } }
            ... on MergedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
            ... on ClosedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
            ... on ReopenedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
            ... on ReadyForReviewEvent { id createdAt actor { login avatarUrl(size: 56) url } }
            ... on ConvertToDraftEvent { id createdAt actor { login avatarUrl(size: 56) url } }
          }
        }
        """)
        _ = try result.timelineItems.pageInfo.nextCursor(after: after)
        return result.timelineItems
    }

    /// Loads a page of inline review threads with the first page of comments for each thread.
    ///
    /// Omit `after` for the first page. Thread and comment pages have separate cursors.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or a returned cursor is invalid.
    public func pullRequestReviewThreads(_ address: PullRequestAddress, after: String? = nil) async throws -> PRConnection<PRThread> {
        let result: ThreadsResult = try await fetchPullRequest(address, after: after, operation: "pullRequestReviewThreads", fields: """
        reviewThreads(first: 25, after: $after) {
          pageInfo { hasNextPage endCursor }
          nodes { id path line diffSide startLine startDiffSide originalLine isResolved isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve comments(first: 20) {
            pageInfo { hasNextPage endCursor }
            nodes { \(PullRequestGraphQLFields.reviewCommentFields) }
          } }
        }
        """)
        _ = try result.reviewThreads.pageInfo.nextCursor(after: after)
        for thread in result.reviewThreads.nodes { _ = try thread.comments.pageInfo.nextCursor() }
        return result.reviewThreads
    }

    /// Loads a page of comments in the review thread identified by its GraphQL node ID.
    ///
    /// Omit `after` for the first page, then use the cursor for that thread's comments.
    /// - Throws: ``GitHubAPIClientError`` if the request fails, the thread is inaccessible,
    ///   or the returned cursor is invalid.
    public func reviewThreadReplies(threadID: String, after: String? = nil) async throws -> PRConnection<PRComment> {
        struct Variables: Encodable { let id: String; let after: String? }
        struct Result: Decodable { let node: ThreadNode? }
        struct ThreadNode: Decodable { let comments: PRConnection<PRComment> }
        let result: Result = try await api.graphQL(operation: "reviewThreadReplies", query: """
        query PRReplies($id: ID!, $after: String) {
          node(id: $id) { ... on PullRequestReviewThread {
            comments(first: 50, after: $after) {
              pageInfo { hasNextPage endCursor }
              nodes { \(PullRequestGraphQLFields.reviewCommentFields) }
            }
          } }
        }
        """, variables: Variables(id: threadID, after: after))
        guard let comments = result.node?.comments else { throw missingPullRequest() }
        _ = try comments.pageInfo.nextCursor(after: after)
        return comments
    }

    /// Reads the latest 50 issue comments, or replies to the supplied review thread, for reconciliation.
    /// A missing match in this bounded response does not prove that a write failed.
    public func recentPullRequestComments(_ address: PullRequestAddress, threadID: String? = nil) async throws -> [PRComment] {
        struct Comments: Decodable { let nodes: [PRComment] }
        struct Result: Decodable { let comments: Comments }
        if let threadID {
            await api.invalidateAuthenticatedReads { key in
                key.operation == "recentReviewThreadReplies" && pullRequestVariables(in: key)?["id"] as? String == threadID
            }
            struct Variables: Encodable { let id: String }
            struct Thread: Decodable { let node: Result? }
            let result: Thread = try await api.graphQL(operation: "recentReviewThreadReplies", query: """
            query PRRecentReplies($id: ID!) {
              node(id: $id) { ... on PullRequestReviewThread {
                comments(last: 50) { nodes { \(PullRequestGraphQLFields.reviewCommentFields) } }
              } }
            }
            """, variables: Variables(id: threadID))
            guard let comments = result.node?.comments else { throw missingPullRequest() }
            return comments.nodes
        }
        await invalidatePullRequestPreflight(address, operation: "recentPullRequestComments")
        let result: Result = try await fetchPullRequest(address, after: nil, operation: "recentPullRequestComments", fields: """
        comments(last: 50) { nodes { \(PullRequestGraphQLFields.issueCommentFields) } }
        """)
        return result.comments.nodes
    }

    /// Reads the latest inline review threads and their starting comments to reconcile a line comment.
    /// Each request covers at most 25 threads. An absent thread cannot establish that a write failed.
    public func recentPullRequestReviewThreads(_ address: PullRequestAddress) async throws -> [PRThread] {
        await invalidatePullRequestPreflight(address, operation: "recentPullRequestReviewThreads")
        let result: ThreadsResult = try await fetchPullRequest(address, after: nil, operation: "recentPullRequestReviewThreads", fields: """
        reviewThreads(last: 25) {
          pageInfo { hasNextPage endCursor }
          nodes { id path line diffSide startLine startDiffSide originalLine isResolved isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve comments(first: 1) {
            pageInfo { hasNextPage endCursor }
            nodes { \(PullRequestGraphQLFields.reviewCommentFields) }
          } }
        }
        """)
        return result.reviewThreads.nodes
    }

    /// Posts a top-level conversation comment and returns the comment confirmed by GitHub.
    ///
    /// Supply the pull request's GraphQL node ID and the Markdown comment body.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or GitHub omits the posted comment.
    public func addPullRequestComment(pullRequestID: String, body: String) async throws -> PRComment {
        struct Variables: Encodable { let id: String; let body: String }
        struct Result: Decodable { let addComment: Payload? }
        struct Payload: Decodable { let commentEdge: Edge? }
        struct Edge: Decodable { let node: PRComment? }
        let result: Result = try await mutatePullRequest(operation: "addPullRequestComment", query: """
        mutation PRComment($id: ID!, $body: String!) {
          addComment(input: {subjectId: $id, body: $body}) {
            commentEdge { node { \(PullRequestGraphQLFields.issueCommentFields) } }
          }
        }
        """, variables: Variables(id: pullRequestID, body: body))
        guard let comment = result.addComment?.commentEdge?.node else { throw missingPullRequestMutation() }
        return comment
    }

    /// Posts a Markdown reply to the inline review thread identified by its GraphQL node ID.
    /// - Returns: The reply confirmed by GitHub.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or GitHub omits the posted reply.
    public func replyToReviewThread(threadID: String, body: String) async throws -> PRComment {
        struct Variables: Encodable { let id: String; let body: String }
        struct Result: Decodable { let addPullRequestReviewThreadReply: Payload? }
        struct Payload: Decodable { let comment: PRComment? }
        let result: Result = try await mutatePullRequest(operation: "replyToReviewThread", query: """
        mutation PRReply($id: ID!, $body: String!) {
          addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $id, body: $body}) {
            comment { \(PullRequestGraphQLFields.reviewCommentFields) }
          }
        }
        """, variables: Variables(id: threadID, body: body))
        guard let comment = result.addPullRequestReviewThreadReply?.comment else { throw missingPullRequestMutation() }
        return comment
    }

    /// Deletes the issue or review comment with the supplied GraphQL node ID.
    ///
    /// The client confirms that the viewer authored the comment and has permission to delete it
    /// before sending the mutation.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or GitHub does not confirm permission
    ///   or deletion.
    public func deletePullRequestComment(commentID: String) async throws {
        let pinned = try await pinnedForPullRequestWrite()
        await pinned.api.invalidateAuthenticatedReads { key in
            key.operation == "pullRequestCommentDeletePermission" && pullRequestVariables(in: key)?["id"] as? String == commentID
        }
        struct PermissionVariables: Encodable { let id: String }
        struct PermissionResult: Decodable { let node: Comment? }
        struct Comment: Decodable {
            let id: String
            let __typename: String
            let viewerDidAuthor: Bool?
            let viewerCanDelete: Bool?
        }
        let permission: PermissionResult = try await pinned.api.graphQL(operation: "pullRequestCommentDeletePermission", query: """
        query PRDeleteCommentPermission($id: ID!) {
          node(id: $id) {
            id __typename
            ... on IssueComment { viewerDidAuthor viewerCanDelete }
            ... on PullRequestReviewComment { viewerDidAuthor viewerCanDelete }
          }
        }
        """, variables: PermissionVariables(id: commentID))
        guard let comment = permission.node, comment.id == commentID,
              comment.viewerDidAuthor == true, comment.viewerCanDelete == true else {
            throw GitHubAPIClientError.invalidResponse(message: "You can only delete your own comments when GitHub permits it. Refresh the conversation and try again.")
        }
        let mutation: String
        switch comment.__typename {
        case "IssueComment": mutation = "deleteIssueComment"
        case "PullRequestReviewComment": mutation = "deletePullRequestReviewComment"
        default: throw GitHubAPIClientError.invalidResponse(message: "This item is not a deletable comment.")
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let token: String }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let clientMutationId: String? }
        let token = UUID().uuidString
        let result: Result = try await pinned.mutatePullRequest(operation: "deletePullRequestComment", query: """
        mutation PRDeleteComment($id: ID!, $token: String!) {
          action: \(mutation)(input: {id: $id, clientMutationId: $token}) { clientMutationId }
        }
        """, variables: Variables(id: commentID, token: token))
        guard result.action?.clientMutationId == token else { throw missingPullRequestMutation() }
    }

    /// Resolves or reopens the inline review thread with the supplied GraphQL node ID.
    /// - Returns: The thread's updated resolution and viewer permissions.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or GitHub does not confirm the thread.
    public func setReviewThreadResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution {
        struct Variables: Encodable { let id: String }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let thread: PRThreadResolution? }
        let mutation = resolved ? "resolveReviewThread" : "unresolveReviewThread"
        let result: Result = try await mutatePullRequest(operation: "setReviewThreadResolved", query: """
        mutation PRResolve($id: ID!) {
          action: \(mutation)(input: {threadId: $id}) {
            thread { id isResolved viewerCanResolve viewerCanUnresolve }
          }
        }
        """, variables: Variables(id: threadID))
        guard let thread = result.action?.thread, thread.id == threadID else { throw missingPullRequestMutation() }
        return thread
    }

    /// Adds or removes the viewer's reaction to the subject with the supplied GraphQL node ID.
    /// - Returns: The subject's updated reaction counts and viewer reaction state.
    /// - Throws: ``GitHubAPIClientError`` if the request fails or GitHub does not confirm the subject.
    public func setPullRequestReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject {
        struct Variables: Encodable { let id: String; let content: PRReactionContent }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let subject: PRReactionSubject? }
        let mutation = added ? "addReaction" : "removeReaction"
        let result: Result = try await mutatePullRequest(operation: "setPullRequestReaction", query: """
        mutation PRReaction($id: ID!, $content: ReactionContent!) {
          action: \(mutation)(input: {subjectId: $id, content: $content}) {
            subject { id \(PullRequestGraphQLFields.reactionFields) }
          }
        }
        """, variables: Variables(id: subjectID, content: content))
        guard let subject = result.action?.subject, subject.id == subjectID else { throw missingPullRequestMutation() }
        return subject
    }

    private struct ActivityResult: Decodable { let timelineItems: PRConnection<PRActivity> }
    private struct ThreadsResult: Decodable { let reviewThreads: PRConnection<PRThread> }
}
