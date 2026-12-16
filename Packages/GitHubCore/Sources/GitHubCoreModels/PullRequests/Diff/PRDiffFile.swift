import Foundation

/// A changed file's path, change counts, and viewed state for the authenticated viewer.
public struct PRDiffFile: Codable, Equatable, Identifiable, Sendable {
    public let path: String
    public let additions: Int
    public let deletions: Int
    public let changeType: String
    public let viewerViewedState: String
    public var id: String { path }
    /// Whether the authenticated viewer has marked the file as viewed.
    public var isViewed: Bool { viewerViewedState == "VIEWED" }
    /// The final path extension, lowercased for file-type comparisons.
    public var fileExtension: String { (path as NSString).pathExtension.lowercased() }
}
