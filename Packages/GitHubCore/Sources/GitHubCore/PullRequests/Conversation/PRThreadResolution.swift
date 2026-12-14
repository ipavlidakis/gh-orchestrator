/// A review thread's resolution state and permissions after a mutation.
public struct PRThreadResolution: Codable, Equatable, Sendable {
    public let id: String
    public let isResolved: Bool
    public let viewerCanResolve: Bool
    public let viewerCanUnresolve: Bool
}
