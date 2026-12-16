import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Submits one formal review, including its line annotations, for the displayed revision.
    ///
    /// The preflight compares both refs and permissions with the same credential snapshot used by
    /// the mutation. GitHub accepts a reviewed commit ID but offers no atomic base/head condition.
    /// - Returns: The review GitHub confirmed, suitable for inserting into the activity timeline.
    /// - Throws: A validation, permission or transport error, or ``PRReviewUnconfirmed`` if
    ///   the mutation may have succeeded. Confirm that outcome with a read before attempting another write.
    public func submitPullRequestReview(_ address: PullRequestAddress, request: PRReviewSubmission) async throws -> PRActivity {
        guard request.hasRequiredContent else { throw PRReviewRejection.invalidContent }
        let pinned = try await pinnedForPullRequestWrite()
        let credentials = try await pinned.api.pinCredentials()
        let operation = "pullRequestReviewPreflight"
        await pinned.invalidatePullRequestPreflight(address, operation: operation)
        let current: ReviewPreflight = try await pinned.fetchPullRequest(address, after: nil, operation: operation, fields: """
        id baseRefOid headRefOid state isArchived locked viewerDidAuthor
        repository { viewerPermission }
        reviews(last: 20) { nodes { id } }
        """)
        let revision = request.revision
        guard current.revision == revision, !revision.id.isEmpty, !revision.baseRefOid.isEmpty, !revision.headRefOid.isEmpty else {
            throw PRReviewRejection.staleRevision
        }
        if let restriction = request.event.restriction(
            state: current.state, isArchived: current.isArchived, locked: current.locked,
            viewerDidAuthor: current.viewerDidAuthor, permission: current.repository.viewerPermission
        ) { throw restriction }

        let attempt = PRReviewUnconfirmed(
            address: address, request: request, knownReviewIDs: Set(current.reviews?.entries.map(\.id) ?? []),
            credentialGeneration: credentials.generation, started: now()
        )
        let mutationID = UUID().uuidString
        let input = ReviewInput(
            clientMutationId: mutationID, pullRequestId: revision.id, commitOID: revision.headRefOid,
            event: request.event, body: request.body.isEmpty ? nil : request.body,
            threads: request.annotations.isEmpty ? nil : request.annotations.map(ReviewInput.Thread.init)
        )
        do {
            let response: ReviewMutationResult = try await pinned.mutatePullRequest(operation: "submitPullRequestReview", query: """
            mutation SubmitPullRequestReview($input: AddPullRequestReviewInput!) {
              addPullRequestReview(input: $input) { clientMutationId pullRequestReview { \(reviewConfirmationFields) } }
            }
            """, variables: ReviewVariables(input: input))
            guard let payload = response.addPullRequestReview, payload.clientMutationId == mutationID,
                  let review = payload.pullRequestReview, review.matches(request) else { throw attempt }
            return review.activity
        } catch is PRWriteUnconfirmed {
            throw attempt
        }
    }

    /// Checks recent GitHub reviews using the same credentials after an unconfirmed write.
    ///
    /// Supply the uncertainty returned by this client. A nil result leaves the write uncertain,
    /// including when subsequent activity or missing line data prevents a match.
    public func confirmPullRequestReview(_ attempt: PRReviewUnconfirmed) async throws -> PRActivity? {
        let pinned = try await pinnedForPullRequestWrite()
        let credentials = try await pinned.api.pinCredentials()
        guard credentials.generation == attempt.credentialGeneration else { return nil }
        let operation = "confirmPullRequestReview"
        await pinned.invalidatePullRequestPreflight(attempt.address, operation: operation)
        let result: ReviewLookup = try await pinned.fetchPullRequest(attempt.address, after: nil, operation: operation, fields: """
        id reviews(last: 20) { nodes { \(reviewConfirmationFields) } }
        """)
        guard result.id == attempt.request.revision.id else { return nil }
        let matches = result.reviews?.entries.filter {
            !attempt.knownReviewIDs.contains($0.activity.id) && $0.matches(attempt.request) &&
                $0.submittedAt.map { $0.timeIntervalSince(attempt.started) >= -1 } == true
        } ?? []
        guard matches.count == 1, let review = matches.first else { return nil }

        if !attempt.request.annotations.isEmpty {
            // The review comment object omits diff sides. Read the thread starts to match original coordinates.
            let operation = "confirmPullRequestReviewAnnotations"
            await pinned.invalidatePullRequestPreflight(attempt.address, operation: operation)
            let result: ReviewThreads = try await pinned.fetchPullRequest(attempt.address, after: nil, operation: operation, fields: """
            reviewThreads(last: 100) {
              nodes { path originalLine originalStartLine diffSide startDiffSide
                comments(first: 1) { nodes { body pullRequestReview { id } } }
              }
            }
            """)
            let annotations = result.reviewThreads.nodes.compactMap { $0.annotation(reviewID: review.activity.id) }
            let actual = Dictionary(grouping: annotations, by: { $0 }).mapValues(\.count)
            let expected = Dictionary(grouping: attempt.request.annotations, by: { $0 }).mapValues(\.count)
            guard actual == expected else { return nil }
        }
        guard try await api.pinCredentials().generation == attempt.credentialGeneration else { return nil }
        return review.activity
    }

    private var reviewConfirmationFields: String {
        """
        __typename \(PullRequestGraphQLFields.commentFields) submittedAt viewerDidAuthor state
        reviewedCommit: commit { oid }
        comments { totalCount }
        """
    }

    private struct ReviewPreflight: Decodable {
        let id: String
        let baseRefOid: String
        let headRefOid: String
        let state: String
        let isArchived: Bool?
        let locked: Bool
        let viewerDidAuthor: Bool
        let repository: Repository
        let reviews: ReviewConnection<ReviewID>?

        struct Repository: Decodable { let viewerPermission: String? }

        var revision: PRDiffRevision { PRDiffRevision(id: id, baseRefOid: baseRefOid, headRefOid: headRefOid) }
    }

    private struct ReviewVariables: Encodable { let input: ReviewInput }

    private struct ReviewInput: Encodable {
        let clientMutationId: String
        let pullRequestId: String
        let commitOID: String
        let event: PRReviewEvent
        let body: String?
        let threads: [Thread]?

        struct Thread: Encodable {
            let path: String
            let line: Int
            let side: PRDiffLineSelection.Side
            let startLine: Int?
            let startSide: PRDiffLineSelection.Side?
            let body: String

            init(_ annotation: PRReviewAnnotation) {
                let selection = annotation.selection
                path = selection.path
                line = selection.end
                side = selection.endSide
                startLine = selection.isRange ? selection.start : nil
                startSide = selection.isRange ? selection.startSide : nil
                body = annotation.body
            }
        }
    }

    private struct ReviewMutationResult: Decodable {
        let addPullRequestReview: Payload?
        struct Payload: Decodable {
            let clientMutationId: String?
            let pullRequestReview: ReviewResult?
        }
    }

    private struct ReviewLookup: Decodable {
        let id: String
        let reviews: ReviewConnection<ReviewResult>?
    }

    private struct ReviewID: Decodable { let id: String }

    private struct ReviewConnection<Node: Decodable>: Decodable {
        let nodes: [Node?]?
        var entries: [Node] { nodes?.compactMap { $0 } ?? [] }
    }

    private struct ReviewResult: Decodable {
        let activity: PRActivity
        let reviewedCommit: Commit?
        let submittedAt: Date?

        struct Commit: Decodable { let oid: String }

        init(from decoder: any Decoder) throws {
            activity = try PRActivity(from: decoder)
            let values = try decoder.container(keyedBy: CodingKeys.self)
            reviewedCommit = try values.decodeIfPresent(Commit.self, forKey: .reviewedCommit)
            submittedAt = try values.decodeIfPresent(Date.self, forKey: .submittedAt)
        }

        private enum CodingKeys: String, CodingKey { case reviewedCommit, submittedAt }

        func matches(_ request: PRReviewSubmission) -> Bool {
            !activity.id.isEmpty && activity.kind == "PullRequestReview" && activity.viewerDidAuthor == true &&
                activity.state == request.event.submittedState && reviewedCommit?.oid == request.revision.headRefOid &&
                activity.reviewCommentCount == request.annotations.count && submittedAt != nil &&
                activity.body.trimmingCharacters(in: .whitespacesAndNewlines) ==
                    request.body.trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }

    private struct ReviewThreads: Decodable {
        let reviewThreads: Connection
        struct Connection: Decodable { let nodes: [Thread] }
        struct Thread: Decodable {
            let path: String
            let originalLine: Int?
            let originalStartLine: Int?
            let diffSide: String
            let startDiffSide: String?
            let comments: Comments

            struct Comments: Decodable { let nodes: [Comment] }
            struct Comment: Decodable {
                let body: String
                let pullRequestReview: ReviewID?
            }

            func annotation(reviewID: String) -> PRReviewAnnotation? {
                guard let comment = comments.nodes.first, comment.pullRequestReview?.id == reviewID,
                      let line = originalLine, let side = PRDiffLineSelection.Side(rawValue: diffSide),
                      let startSide = PRDiffLineSelection.Side(rawValue: startDiffSide ?? diffSide),
                      let selection = PRDiffLineSelection(
                        path: path, start: originalStartLine ?? line, end: line, startSide: startSide, endSide: side
                      ) else { return nil }
                return PRReviewAnnotation(selection: selection, body: comment.body)
            }
        }
    }
}
