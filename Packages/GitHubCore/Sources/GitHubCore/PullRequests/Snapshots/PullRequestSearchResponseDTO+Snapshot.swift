import Foundation

extension PullRequestSearchResponseDTO.SearchNodeDTO {
    func snapshot(in repository: GitHubRepository) throws -> PullRequestSnapshotItem? {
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

        let unresolvedCount = reviewThreads?.nodes.reduce(into: 0) { count, thread in
            if !thread.isResolved && !thread.isOutdated {
                count += 1
            }
        } ?? 0

        let unresolvedComments = (reviewThreads?.nodes ?? [])
            .filter { !$0.isResolved && !$0.isOutdated }
            .flatMap { thread in
                (thread.comments?.nodes ?? []).compactMap { comment -> UnresolvedReviewCommentSnapshot? in
                    guard
                        let url = comment.url,
                        let authorLogin = comment.author?.login,
                        let bodyText = comment.bodyText,
                        let filePath = thread.path,
                        !bodyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    else {
                        return nil
                    }

                    return UnresolvedReviewCommentSnapshot(
                        url: url,
                        authorLogin: authorLogin,
                        bodyText: bodyText,
                        filePath: filePath,
                        authorAvatarURL: comment.author?.avatarUrl,
                        createdAt: comment.createdAt
                    )
                }
            }

        let mappedCheckRuns = statusCheckRollup?.contexts.nodes.compactMap { context in
            mapCheckRun(context)
        } ?? []

        let mappedStatusContexts = statusCheckRollup?.contexts.nodes.compactMap { context in
            mapStatusContext(context)
        } ?? []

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
            unresolvedReviewThreadCount: unresolvedCount,
            unresolvedReviewComments: unresolvedComments,
            checkRollupState: mapCheckRollupState(statusCheckRollup?.state),
            checkRuns: mappedCheckRuns,
            statusContexts: mappedStatusContexts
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

    private func mapCheckRun(_ context: PullRequestSearchResponseDTO.CheckContextNodeDTO) -> CheckRunSnapshot? {
        guard context.typename == "CheckRun",
              let name = context.name,
              let status = context.status
        else {
            return nil
        }

        return CheckRunSnapshot(
            name: name,
            status: status,
            conclusion: context.conclusion,
            detailsURL: context.detailsUrl,
            completedAt: context.completedAt,
            appName: context.checkSuite?.app?.name,
            appSlug: context.checkSuite?.app?.slug,
            workflowRun: mapWorkflowRun(context.checkSuite?.workflowRun)
        )
    }

    private func mapStatusContext(_ context: PullRequestSearchResponseDTO.CheckContextNodeDTO) -> StatusContextSnapshot? {
        guard context.typename == "StatusContext",
              let name = context.context,
              let state = context.state
        else {
            return nil
        }

        return StatusContextSnapshot(
            context: name,
            state: state,
            targetURL: context.targetUrl,
            description: context.description
        )
    }

    private func mapWorkflowRun(
        _ workflowRun: PullRequestSearchResponseDTO.WorkflowRunDTO?
    ) -> WorkflowRunReferenceSnapshot? {
        guard let workflowRun else {
            return nil
        }

        return WorkflowRunReferenceSnapshot(
            id: workflowRun.databaseId,
            url: workflowRun.url,
            workflowName: workflowRun.workflow?.name
        )
    }
}
