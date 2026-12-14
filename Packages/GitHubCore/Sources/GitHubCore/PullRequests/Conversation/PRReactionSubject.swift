/// The subject's reaction state after a reaction is added or removed.
public struct PRReactionSubject: Decodable, Sendable {
    public let id: String
    public let viewerCanReact: Bool
    public let reactionGroups: [PRReactionGroup]
}
