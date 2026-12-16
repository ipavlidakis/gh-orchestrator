/// The subject's reaction state after a reaction is added or removed.
public struct PRReactionSubject: Codable, Equatable, Sendable {
    public let id: String
    public let viewerCanReact: Bool
    public let reactionGroups: [PRReactionGroup]
}
