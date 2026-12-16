/// A transient plain-text preview of a GitHub Actions job log.
public struct ActionsJobLog: Codable, Equatable, Sendable {
    /// The part of the log shown when the full log exceeds a preview limit.
    public enum Truncation: String, Codable, Equatable, Sendable {
        case beginning
        case end
    }

    public let text: String
    public let truncation: Truncation?
    public var isTruncated: Bool { truncation != nil }

    /// Copies the transient preview produced by an independent backend.
    public init(text: String, truncation: Truncation?) {
        self.text = text
        self.truncation = truncation
    }
}
