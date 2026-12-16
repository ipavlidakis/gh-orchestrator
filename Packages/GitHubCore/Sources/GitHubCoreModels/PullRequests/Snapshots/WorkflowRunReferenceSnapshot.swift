import Foundation

/// A workflow run associated with a check suite.
public struct WorkflowRunReferenceSnapshot: Equatable, Sendable {
    public let id: Int
    public let url: URL?
    public let workflowName: String?

    /// Creates a workflow run reference using its GitHub database ID.
    public init(id: Int, url: URL? = nil, workflowName: String? = nil) {
        self.id = id
        self.url = url
        self.workflowName = workflowName
    }
}
