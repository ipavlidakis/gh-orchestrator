import Foundation

/// A legacy commit status context reported for a pull request.
public struct StatusContextSnapshot: Equatable, Sendable {
    public let context: String
    public let state: String
    public let targetURL: URL?
    public let description: String?

    /// Creates a snapshot of the named status context and its reported state.
    public init(
        context: String,
        state: String,
        targetURL: URL? = nil,
        description: String? = nil
    ) {
        self.context = context
        self.state = state
        self.targetURL = targetURL
        self.description = description
    }
}
