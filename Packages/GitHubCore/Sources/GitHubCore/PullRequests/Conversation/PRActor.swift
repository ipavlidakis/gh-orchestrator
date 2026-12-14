import Foundation

/// The GitHub account associated with a pull request, comment, or timeline event.
public struct PRActor: Codable, Equatable, Sendable {
    public let login: String
    public let avatarUrl: URL?
    public let url: URL?
}
