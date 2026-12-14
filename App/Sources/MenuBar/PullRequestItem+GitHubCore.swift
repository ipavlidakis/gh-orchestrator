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
import GitHubCore

extension PullRequestItem {
    init(_ snapshot: GitHubCore.PullRequestSnapshotItem) {
        self.init(
            repository: ObservedRepository(snapshot.repository),
            number: snapshot.number,
            title: snapshot.title,
            url: snapshot.url,
            authorLogin: snapshot.authorLogin,
            isDraft: snapshot.isDraft,
            createdAt: snapshot.createdAt,
            updatedAt: snapshot.updatedAt,
            reviewStatus: ReviewStatus(snapshot.reviewStatus),
            mergeable: MergeableState(snapshot.mergeable),
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: CheckRollupState(snapshot.checkRollupState),
            externalChecks: [],
            workflowRuns: []
        )
    }

    var isReadyToMerge: Bool {
        !isDraft && reviewStatus == .approved && checkRollupState == .passing && mergeable == .mergeable
    }

    init(_ item: GitHubCore.PullRequestItem) {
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
    init(_ status: GitHubCore.ReviewStatus) {
        self = switch status {
        case .none: .none
        case .reviewRequired: .reviewRequired
        case .approved: .approved
        case .changesRequested: .changesRequested
        }
    }
}

private extension MergeableState {
    init(_ state: GitHubCore.MergeableState) {
        self = switch state {
        case .conflicting: .conflicting
        case .mergeable: .mergeable
        case .unknown: .unknown
        }
    }
}

private extension CheckRollupState {
    init(_ state: GitHubCore.CheckRollupState) {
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
    init(_ comment: GitHubCore.UnresolvedReviewCommentItem) {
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
    init(_ check: GitHubCore.ExternalCheckItem) {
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
    init(_ run: GitHubCore.WorkflowRunItem) {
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
    init(_ job: GitHubCore.ActionJobItem) {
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
    init(_ step: GitHubCore.ActionStepItem) {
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


extension GitHubCore.CheckRollupState {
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
    init(_ details: GitHubCore.DashboardCheckDetails) {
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
    init(_ detail: GitHubCore.DashboardReviewComments) {
        self.init(threadCount: detail.threadCount, comments: detail.comments.map { comment in
            UnresolvedReviewCommentItem(
                url: comment.url, authorLogin: comment.authorLogin, bodyText: comment.bodyText,
                filePath: comment.filePath, authorAvatarURL: comment.authorAvatarURL, createdAt: comment.createdAt
            )
        })
    }
}
