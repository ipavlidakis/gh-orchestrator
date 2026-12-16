import GitHubCoreModels
import Foundation

extension NotificationRepositoryReader {
    func threadFields(first: Int, after: String?) -> String {
        """
        reviewThreads(first: \(first)\(after.map { ", after: \($0)" } ?? "")) {
          totalCount pageInfo { hasNextPage endCursor }
          nodes {
            id path isResolved isOutdated
            comments(first: 10) { \(commentFields) }
          }
        }
        """
    }

    private var commentFields: String {
        """
        totalCount pageInfo { hasNextPage endCursor }
        nodes { url bodyText createdAt author { login } }
        """
    }

    func readComments(_ row: Row) async throws -> [UnresolvedReviewCommentSnapshot] {
        guard let address = PullRequestAddress(repository: request.repository, number: row.number),
              let first = row.reviewThreads else { throw incompleteNotificationRead() }
        let threads = try await first.readAll(identifiedBy: \.id) { cursor in
            let page: Threads = try await client.fetchPullRequest(
                address, after: cursor, operation: "notificationReviewThreads",
                fields: threadFields(first: 10, after: "$after")
            )
            return page.reviewThreads
        }

        var comments: [UnresolvedReviewCommentSnapshot] = []
        for thread in threads where !thread.isResolved && !thread.isOutdated {
            guard let firstComments = thread.comments else { throw incompleteNotificationRead() }
            let entries = try await firstComments.readAll(identifiedBy: \.url) { cursor in
                let result: ThreadPage = try await client.api.graphQL(operation: "notificationReviewComments", query: """
                query NotificationReviewComments($id: ID!, $cursor: String!) {
                  node(id: $id) { ... on PullRequestReviewThread {
                    id path isResolved isOutdated
                    comments(first: 10, after: $cursor) { \(commentFields) }
                  } }
                }
                """, variables: ThreadVariables(id: thread.id, cursor: cursor))
                guard let node = result.node, node.id == thread.id, node.path == thread.path,
                      !node.isResolved, !node.isOutdated, let page = node.comments else {
                    throw incompleteNotificationRead()
                }
                return page
            }
            comments += entries.compactMap { comment in
                guard let author = comment.author, !comment.bodyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                    return nil
                }
                return UnresolvedReviewCommentSnapshot(
                    url: comment.url, authorLogin: author.login, bodyText: comment.bodyText,
                    filePath: thread.path, createdAt: comment.createdAt
                )
            }
        }
        return comments
    }

    struct Thread: Decodable {
        let id: String
        let path: String
        let isResolved: Bool
        let isOutdated: Bool
        let comments: NotificationConnection<Comment>?
    }

    struct Comment: Decodable {
        let url: URL
        let bodyText: String
        let createdAt: Date
        let author: Author?
    }

    private struct Threads: Decodable {
        let reviewThreads: NotificationConnection<Thread>
    }

    private struct ThreadPage: Decodable {
        let node: Thread?
    }

    private struct ThreadVariables: Encodable {
        let id: String
        let cursor: String
    }
}
