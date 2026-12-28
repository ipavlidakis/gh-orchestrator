import Foundation

/// An organization team that can be asked for a review.
public struct PRTeam: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let name: String
    public let slug: String
    public let avatarUrl: URL?
    public let url: URL?
}
