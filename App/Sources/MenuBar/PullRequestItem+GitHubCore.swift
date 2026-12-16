import enum GHOrchestratorCore.CheckRollupState
import enum GHOrchestratorCore.MergeableState
import enum GHOrchestratorCore.ReviewStatus
import struct GHOrchestratorCore.ActionJobItem
import struct GHOrchestratorCore.ActionStepItem
import struct GHOrchestratorCore.ExternalCheckItem
import struct GHOrchestratorCore.ObservedRepository
import struct GHOrchestratorCore.PullRequestItem
import struct GHOrchestratorCore.UnresolvedReviewCommentItem
import struct GHOrchestratorCore.WorkflowRunItem
import GitHubCoreModels

extension PullRequestItem {
    init(_ row: GitHubCoreModels.DashboardListing.Row, repository: ObservedRepository) {
        self.init(
            repository: repository,
            number: row.revision.address.number,
            title: row.title,
            url: row.url,
            authorLogin: row.authorLogin,
            isDraft: row.isDraft,
            createdAt: row.createdAt,
            updatedAt: row.updatedAt,
            reviewStatus: ReviewStatus(row.reviewStatus),
            mergeable: MergeableState(row.mergeable),
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: CheckRollupState(row.checkRollupState),
            externalChecks: [],
            workflowRuns: []
        )
    }

    var isReadyToMerge: Bool {
        !isDraft && reviewStatus == .approved && checkRollupState == .passing && mergeable == .mergeable
    }

    init(_ item: GitHubCoreModels.PullRequestItem) {
        self.init(
            repository: ObservedRepository(item.repository),
            number: item.number,
            title: item.title,
            url: item.url,
            authorLogin: item.authorLogin,
            isDraft: item.isDraft,
            createdAt: item.createdAt,
            updatedAt: item.updatedAt,
            reviewStatus: ReviewStatus(item.reviewStatus),
            mergeable: item.mergeable.map(MergeableState.init),
            unresolvedReviewThreadCount: item.unresolvedReviewThreadCount,
            unresolvedReviewComments: item.unresolvedReviewComments.map(UnresolvedReviewCommentItem.init),
            checkRollupState: CheckRollupState(item.checkRollupState),
            externalChecks: item.externalChecks.map(ExternalCheckItem.init),
            workflowRuns: item.workflowRuns.map(WorkflowRunItem.init)
        )
    }
}

private extension ReviewStatus {
    init(_ status: GitHubCoreModels.ReviewStatus) {
        self = switch status {
        case .none: .none
        case .reviewRequired: .reviewRequired
        case .approved: .approved
        case .changesRequested: .changesRequested
        }
    }
}

private extension MergeableState {
    init(_ state: GitHubCoreModels.MergeableState) {
        self = switch state {
        case .conflicting: .conflicting
        case .mergeable: .mergeable
        case .unknown: .unknown
        }
    }
}

private extension CheckRollupState {
    init(_ state: GitHubCoreModels.CheckRollupState) {
        self = switch state {
        case .none: .none
        case .unavailable: .unavailable
        case .pending: .pending
        case .passing: .passing
        case .failing: .failing
        }
    }
}

private extension UnresolvedReviewCommentItem {
    init(_ comment: GitHubCoreModels.UnresolvedReviewCommentItem) {
        self.init(
            url: comment.url,
            authorLogin: comment.authorLogin,
            bodyText: comment.bodyText,
            filePath: comment.filePath,
            authorAvatarURL: comment.authorAvatarURL,
            createdAt: comment.createdAt
        )
    }
}

private extension ExternalCheckItem {
    init(_ check: GitHubCoreModels.ExternalCheckItem) {
        self.init(
            name: check.name,
            status: check.status,
            conclusion: check.conclusion,
            detailsURL: check.detailsURL,
            summary: check.summary
        )
    }
}

private extension WorkflowRunItem {
    init(_ run: GitHubCoreModels.WorkflowRunItem) {
        self.init(
            id: run.id,
            name: run.name,
            status: run.status,
            conclusion: run.conclusion,
            detailsURL: run.detailsURL,
            jobs: run.jobs.map(ActionJobItem.init)
        )
    }
}

private extension ActionJobItem {
    init(_ job: GitHubCoreModels.ActionJobItem) {
        self.init(
            id: job.id,
            name: job.name,
            status: job.status,
            conclusion: job.conclusion,
            createdAt: job.createdAt,
            startedAt: job.startedAt,
            completedAt: job.completedAt,
            detailsURL: job.detailsURL,
            steps: job.steps.map(ActionStepItem.init)
        )
    }
}

private extension ActionStepItem {
    init(_ step: GitHubCoreModels.ActionStepItem) {
        self.init(
            number: step.number,
            name: step.name,
            status: step.status,
            conclusion: step.conclusion,
            startedAt: step.startedAt,
            completedAt: step.completedAt,
            detailsURL: step.detailsURL
        )
    }
}


extension GitHubCoreModels.CheckRollupState {
    init(_ state: CheckRollupState) {
        switch state {
        case .none: self = .none
        case .unavailable: self = .unavailable
        case .pending: self = .pending
        case .passing: self = .passing
        case .failing: self = .failing
        }
    }
}

extension DashboardChecks {
    init(_ details: GitHubCoreModels.DashboardCheckDetails) {
        let actions = details.externalChecks.enumerated().compactMap { index, check in
            check.actionsTarget.map { (index, $0) }
        }
        self.init(
            workflowRuns: details.workflowRuns.map(WorkflowRunItem.init),
            externalChecks: details.externalChecks.map(ExternalCheckItem.init),
            externalActionsTargets: Dictionary(uniqueKeysWithValues: actions)
        )
    }
}

extension DashboardComments {
    init(_ detail: GitHubCoreModels.DashboardReviewComments) {
        self.init(threadCount: detail.threadCount, comments: detail.comments.map { comment in
            UnresolvedReviewCommentItem(
                url: comment.url, authorLogin: comment.authorLogin, bodyText: comment.bodyText,
                filePath: comment.filePath, authorAvatarURL: comment.authorAvatarURL, createdAt: comment.createdAt
            )
        })
    }
}
