import GHOrchestratorCore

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

    var isEmpty: Bool { workflowRuns.isEmpty && externalChecks.isEmpty }
}

struct DashboardComments: Equatable, Sendable {
    let threadCount: Int
    let comments: [UnresolvedReviewCommentItem]
}
