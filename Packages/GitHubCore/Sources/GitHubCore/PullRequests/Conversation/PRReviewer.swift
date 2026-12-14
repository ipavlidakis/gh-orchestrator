import Foundation

/// An account that can be requested to review a pull request.
public struct PRReviewer: Decodable, Identifiable, Equatable, Sendable {
    public let id: String
    public let login: String
    public let name: String?
    public let avatarUrl: URL?
    public let url: URL?
}
