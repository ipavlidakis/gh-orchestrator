import GitHubCoreModels
import Foundation

extension PullRequestSearchResponseDTO.SearchNodeDTO {
    func snapshot(
        in repository: GitHubRepository,
        dashboardRevision: DashboardPullRequestRevision? = nil,
        checksWithheld: Bool = false
    ) throws -> PullRequestSnapshotItem? {
        guard typename == "PullRequest" else {
            return nil
        }

        guard
            let number,
            let title,
            let url,
            let isDraft,
            let updatedAt
        else {
            throw PullRequestSnapshotServiceError.invalidResponse(
                message: "Missing required pull request fields in GraphQL response"
            )
        }

        let comments = reviewThreads?.unresolvedComments

        return PullRequestSnapshotItem(
            repository: repository,
            number: number,
            title: title,
            url: url,
            authorLogin: author?.login,
            isDraft: isDraft,
            createdAt: createdAt,
            updatedAt: updatedAt,
            reviewStatus: mapReviewStatus(reviewDecision),
            mergeable: mergeable.flatMap(MergeableState.init(rawValue:)) ?? .unknown,
            unresolvedReviewThreadCount: comments?.threadCount ?? 0,
            unresolvedReviewComments: comments?.comments ?? [],
            checkRollupState: dashboardRevision.map { revision in
                guard !checksWithheld, let head = revision.headOID,
                      let node = commits?.nodes?.last, let commit = node?.commit, commit.oid?.lowercased() == head else { return .unavailable }
                return commit.verdict
            } ?? mapCheckRollupState(statusCheckRollup?.state),
            checkRuns: statusCheckRollup?.contexts.checkRuns ?? [],
            statusContexts: statusCheckRollup?.contexts.statusContexts ?? [],
            dashboardRevision: dashboardRevision
        )
    }

    private func mapReviewStatus(_ reviewDecision: String?) -> ReviewStatus {
        switch reviewDecision {
        case "APPROVED":
            return .approved
        case "CHANGES_REQUESTED":
            return .changesRequested
        case "REVIEW_REQUIRED":
            return .reviewRequired
        default:
            return .none
        }
    }

    private func mapCheckRollupState(_ state: String?) -> CheckRollupState {
        switch state {
        case "SUCCESS":
            return .passing
        case "EXPECTED", "PENDING", "IN_PROGRESS", "QUEUED":
            return .pending
        case "ERROR", "FAILURE", "TIMED_OUT", "ACTION_REQUIRED", "STARTUP_FAILURE", "STALE", "CANCELLED":
            return .failing
        default:
            return .none
        }
    }
}
