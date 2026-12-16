import Foundation
import GitHubCoreModels

extension BackendXPCDashboardRow.Checks {
    var rollup: CheckRollupState {
        switch self {
        case .missing: .none
        case .withheld: .unavailable
        case .pending: .pending
        case .successful: .passing
        case .failed: .failing
        }
    }
}

struct BackendXPCDashboardQueryLimits: Codable, Equatable, Sendable {
    let searchResultLimit: Int
    let reviewThreadLimit: Int
    let reviewThreadCommentLimit: Int
    let checkContextLimit: Int

    init(_ limits: PullRequestSnapshotQueryLimits) {
        searchResultLimit = limits.searchResultLimit
        reviewThreadLimit = limits.reviewThreadLimit
        reviewThreadCommentLimit = limits.reviewThreadCommentLimit
        checkContextLimit = limits.checkContextLimit
    }

    var domain: PullRequestSnapshotQueryLimits {
        .init(
            searchResultLimit: searchResultLimit, reviewThreadLimit: reviewThreadLimit,
            reviewThreadCommentLimit: reviewThreadCommentLimit, checkContextLimit: checkContextLimit
        )
    }
}

enum BackendXPCDashboardRead: Codable, Equatable, Sendable {
    case checks(BackendXPCReference, verdict: CheckRollupState, limits: BackendXPCDashboardQueryLimits)
    case reviewComments(BackendXPCReference, limits: BackendXPCDashboardQueryLimits)
    case confirmRetry(BackendXPCReference, runID: Int, jobID: Int, command: UUID)

    var reference: BackendXPCReference {
        switch self {
        case .checks(let reference, _, _), .reviewComments(let reference, _), .confirmRetry(let reference, _, _, _):
            reference
        }
    }

    func accepts(_ value: BackendXPCDashboardReadResult) -> Bool {
        switch (self, value) {
        case (.checks, .checks), (.reviewComments, .reviewComments), (.confirmRetry, .retryConfirmed): true
        default: false
        }
    }
}

enum BackendXPCDashboardReadResult: Codable, Equatable, Sendable {
    case checks(DashboardCheckDetails)
    case reviewComments(DashboardReviewComments)
    case retryConfirmed(Bool)
}

enum BackendXPCDashboardWrite: Codable, Equatable, Sendable {
    case rerunJob(BackendXPCReference, runID: Int, jobID: Int, command: UUID)

    var reference: BackendXPCReference {
        switch self {
        case .rerunJob(let reference, _, _, _): reference
        }
    }

    var commandID: UUID {
        switch self {
        case .rerunJob(_, _, _, let command): command
        }
    }

    var invalidation: BackendXPCScope { .actions(reference.address) }

    func accepts(_ value: BackendXPCDashboardWriteResult) -> Bool {
        switch (self, value) {
        case (.rerunJob, .rerunAccepted): true
        }
    }
}

enum BackendXPCDashboardWriteResult: Codable, Equatable, Sendable {
    case rerunAccepted
}

enum BackendXPCDashboardFailure: LocalizedError, Codable, Equatable, Sendable {
    case detail(DashboardDetailError)
    case jobRetryStatus(Int)
    case workflowJobs(runID: Int, status: Int?)
    case requestStatus(Int)
    case unavailable

    var errorDescription: String? {
        switch self {
        case .detail(let error): error.localizedDescription
        case .jobRetryStatus(401): "GitHub rejected the job retry. Sign in again and retry."
        case .jobRetryStatus(403): "GitHub denied the job retry. Check repository write access and Actions permissions."
        case .jobRetryStatus(let status): "GitHub could not retry the job (HTTP \(status))."
        case .workflowJobs(let runID, 403): "GitHub denied access to jobs for workflow run \(runID)."
        case .workflowJobs(let runID, let status?): "GitHub could not load jobs for workflow run \(runID) (HTTP \(status))."
        case .workflowJobs(let runID, nil): "GitHub could not load jobs for workflow run \(runID). Try again."
        case .requestStatus(let status): "GitHub could not load pull request details (HTTP \(status))."
        case .unavailable: "GitHub could not load pull request details. Try again."
        }
    }
}
