/// A single line or range on one or both sides of a pull request diff.
public struct PRDiffLineSelection: Hashable, Sendable {
    /// The side of the diff containing a line.
    public enum Side: String, Sendable, Encodable {
        /// The base side, including lines removed by the change.
        case left = "LEFT"
        /// The head side, including lines added by the change.
        case right = "RIGHT"
    }

    public let path: String
    public let start: Int
    public let end: Int
    public let startSide: Side
    public let endSide: Side

    /// Whether the endpoints identify distinct lines or sides.
    public var isRange: Bool { start != end || startSide != endSide }

    /// Creates a selection with positive line numbers and a nonempty path.
    ///
    /// For selections on one side, the end line must be at or after the start line.
    public init?(path: String, start: Int, end: Int, startSide: Side, endSide: Side) {
        guard !path.isEmpty, start > 0, end > 0, startSide != endSide || end >= start else { return nil }
        self.path = path
        self.start = start
        self.end = end
        self.startSide = startSide
        self.endSide = endSide
    }
}
