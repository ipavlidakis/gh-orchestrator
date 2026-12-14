import Foundation

/// A check run or legacy status context associated with a pull request commit.
public struct PRCheck: Decodable, Identifiable, Sendable {
    public let name: String
    public let status: String
    public let conclusion: String?
    public let url: URL?
    public var id: String { "\(name):\(url?.absoluteString ?? "")" }

    private enum CodingKeys: String, CodingKey { case name, context, status, state, conclusion, detailsUrl, targetUrl }
    /// Decodes either a check run or a legacy GitHub status context into a common check result.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? c.decode(String.self, forKey: .context)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "COMPLETED"
        conclusion = try c.decodeIfPresent(String.self, forKey: .conclusion) ?? c.decodeIfPresent(String.self, forKey: .state)
        url = try c.decodeIfPresent(URL.self, forKey: .detailsUrl) ?? c.decodeIfPresent(URL.self, forKey: .targetUrl)
    }
}
