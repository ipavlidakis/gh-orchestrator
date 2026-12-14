/// A merge action with the head commit and base branch the caller reviewed.
public struct PRMergeRequest: Codable, Equatable, Sendable {
    public let method: PRMergeMethod
    public let action: PRMergeAction
    public let expectedHeadOID: String
    public let expectedBaseRefName: String

    /// Whether the immediate merge requests an authorized rules bypass.
    public let bypassRules: Bool

    /// Creates an action for the reviewed head commit and base branch.
    public init(
        method: PRMergeMethod,
        action: PRMergeAction,
        expectedHeadOID: String,
        expectedBaseRefName: String,
        bypassRules: Bool = false
    ) {
        self.method = method
        self.action = action
        self.expectedHeadOID = expectedHeadOID
        self.expectedBaseRefName = expectedBaseRefName
        self.bypassRules = bypassRules
    }
}
