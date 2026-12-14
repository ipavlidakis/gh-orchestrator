import Foundation

/// The metadata GitHub returns for a published release.
public struct GitHubRelease: Decodable, Equatable, Sendable {
    /// The Git tag associated with the release.
    public let tagName: String
    /// The release title, if supplied.
    public let name: String?
    /// The release notes, if supplied.
    public let body: String?
    /// The GitHub page for the release.
    public let htmlURL: URL
    /// The date GitHub reports for publication.
    public let publishedAt: Date?
    /// The files attached to the release.
    public let assets: [GitHubReleaseAsset]

    private enum CodingKeys: String, CodingKey {
        case tagName = "tag_name"
        case name
        case body
        case htmlURL = "html_url"
        case publishedAt = "published_at"
        case assets
    }
}
