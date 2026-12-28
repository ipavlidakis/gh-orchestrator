import Foundation

/// A repository milestone.
public struct PRMilestone: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let number: Int
    public let title: String
    public let url: URL
    public let dueOn: Date?
    /// The completed share, from 0 to 100.
    public let progressPercentage: Double
}
