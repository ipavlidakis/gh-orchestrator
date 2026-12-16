import Foundation

/// A file attached to a GitHub release.
public struct GitHubReleaseAsset: Decodable, Equatable, Sendable {
    /// The file name GitHub reports for the asset.
    public let name: String
    /// The URL for downloading the asset.
    public let browserDownloadURL: URL
    /// The asset size in bytes.
    public let size: Int
    /// The media type GitHub reports, if present.
    public let contentType: String?

    private enum CodingKeys: String, CodingKey {
        case name
        case browserDownloadURL = "browser_download_url"
        case size
        case contentType = "content_type"
    }
}
