/// The aggregate and viewer participation for one reaction on a subject.
public struct PRReactionGroup: Codable, Equatable, Sendable {
    public let content: PRReactionContent
    public let viewerHasReacted: Bool
    public let reactors: Reactors

    /// The number of accounts that added this reaction.
    public struct Reactors: Codable, Equatable, Sendable {
        public let totalCount: Int
    }
}
