import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Reads the current comment from GitHub by node ID, checking its type and parent.
    /// Use this to compare an existing draft with the server or verify an uncertain write.
    public func pullRequestComment(_ target: PRCommentTarget) async throws -> PRComment {
        try await withAuthenticatedReads { try await $0.freshPullRequestComment(target) }
    }

    /// Updates a comment after checking its parent, permission, and expected Markdown revision.
    ///
    /// - Returns: The requested body confirmed by GitHub, including when it was already applied.
    /// - Throws: ``PRActionRejection`` for a stale baseline, unavailable comment or blank body,
    ///   or ``PRWriteUnconfirmed`` if a write may have applied and a read cannot confirm it.
    public func updatePullRequestComment(
        _ target: PRCommentTarget, body: String, expected: PRCommentVersion
    ) async throws -> PRComment {
        guard !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw PRActionRejection.emptyComment }
        let pinned = try await pinnedForPullRequestWrite()
        let current = try await pinned.freshPullRequestComment(target)
        if current.body.utf8.elementsEqual(body.utf8) { return current }
        guard current.viewerCanUpdate == true else { throw PRActionRejection.unavailableComment }
        guard current.editVersion == expected else { throw PRActionRejection.staleComment }

        struct Variables: Encodable { let id: String; let body: String }
        struct Result: Decodable { let action: Payload? }
        struct Payload: Decodable { let comment: PRComment? }
        let fields = commentEditingFields(target.kind)
        let mutation = target.kind == .issue ? "updateIssueComment" : "updatePullRequestReviewComment"
        let inputID = target.kind == .issue ? "id" : "pullRequestReviewCommentId"
        let responseKey = target.kind == .issue ? "issueComment" : "pullRequestReviewComment"
        do {
            let result: Result = try await pinned.mutatePullRequest(operation: mutation, query: """
            mutation PREditComment($id: ID!, $body: String!) {
              action: \(mutation)(input: {\(inputID): $id, body: $body}) {
                comment: \(responseKey) { \(fields) }
              }
            }
            """, variables: Variables(id: target.id, body: body))
            guard let updated = result.action?.comment, updated.id == target.id,
                  updated.pullRequest?.id == target.pullRequestID,
                  updated.body.utf8.elementsEqual(body.utf8) else { throw missingPullRequestMutation() }
            return updated
        } catch let error as PRWriteUnconfirmed {
            if let updated = try? await pinned.freshPullRequestComment(target),
               updated.body.utf8.elementsEqual(body.utf8) { return updated }
            throw error
        }
    }

    private func freshPullRequestComment(_ target: PRCommentTarget) async throws -> PRComment {
        // A review body changes only in the Rust runtime; this client has no mutation for it.
        guard target.kind != .reviewBody else { throw PRActionRejection.unavailableComment }
        struct Variables: Encodable { let id: String }
        struct Result: Decodable { let node: Node? }
        struct Node: Decodable {
            let comment: PRComment?
            enum CodingKeys: String, CodingKey { case id }

            init(from decoder: any Decoder) throws {
                let values = try decoder.container(keyedBy: CodingKeys.self)
                // A node of the wrong type has none of the type-specific fields.
                comment = values.contains(.id) ? try PRComment(from: decoder) : nil
            }
        }
        let operation = "pullRequestCommentEditPreflight"
        await api.invalidateAuthenticatedReads { key in
            key.operation == operation && pullRequestVariables(in: key)?["id"] as? String == target.id
        }
        let result: Result = try await api.graphQL(operation: operation, query: """
        query PREditableComment($id: ID!) {
          node(id: $id) { ... on \(target.kind.rawValue) { \(commentEditingFields(target.kind)) } }
        }
        """, variables: Variables(id: target.id))
        guard let comment = result.node?.comment, comment.id == target.id,
              comment.pullRequest?.id == target.pullRequestID else { throw PRActionRejection.unavailableComment }
        return comment
    }

    private func commentEditingFields(_ kind: PRCommentTarget.Kind) -> String {
        let fields = kind == .issue ? PullRequestGraphQLFields.issueCommentFields : PullRequestGraphQLFields.reviewCommentFields
        return "\(fields) pullRequest { id }"
    }
}
