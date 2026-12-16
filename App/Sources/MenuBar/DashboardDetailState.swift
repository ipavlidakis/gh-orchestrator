import GHOrchestratorCore
import enum GitHubCoreModels.ActionsCheckTarget

enum DashboardDetailState<Value: Equatable>: Equatable {
    case unloaded
    case loading(Value?)
    case loaded(Value)
    case failed(String, Value?)

    var value: Value? {
        switch self {
        case .unloaded: nil
        case .loading(let value), .failed(_, let value): value
        case .loaded(let value): value
        }
    }
}

struct DashboardChecks: Equatable, Sendable {
    let workflowRuns: [WorkflowRunItem]
    let externalChecks: [ExternalCheckItem]
    let externalActionsTargets: [Int: ActionsCheckTarget]

    init(
        workflowRuns: [WorkflowRunItem], externalChecks: [ExternalCheckItem],
        externalActionsTargets: [Int: ActionsCheckTarget] = [:]
    ) {
        self.workflowRuns = workflowRuns
        self.externalChecks = externalChecks
        self.externalActionsTargets = externalActionsTargets
    }

    var isEmpty: Bool { workflowRuns.isEmpty && externalChecks.isEmpty }
}

struct DashboardComments: Equatable, Sendable {
    let threadCount: Int
    let comments: [UnresolvedReviewCommentItem]
}
