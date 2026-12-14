import Foundation

/// A check run or legacy status context associated with a pull request commit.
public struct PRCheck: Decodable, Identifiable, Sendable {
    public let name: String
    public let status: String
    public let conclusion: String?
    public let url: URL?
    private let nodeID: String?
    private let suite: CheckSuite?
    public var id: String { nodeID ?? "\(name):\(url?.absoluteString ?? "")" }

    /// Returns an Actions target only for a GitHub Actions check with a same-repository GitHub job link.
    public func actionsTarget(in repository: GitHubRepository) -> ActionsCheckTarget? {
        guard suite?.app?.slug == "github-actions", let url else { return nil }
        return ActionsCheckTarget(actionsJobURL: url, repository: repository)
    }

    private struct CheckSuite: Decodable {
        let app: App?
        struct App: Decodable { let slug: String? }
    }

    private enum CodingKeys: String, CodingKey { case name, context, status, state, conclusion, detailsUrl, targetUrl, id, checkSuite }
    /// Decodes either a check run or a legacy GitHub status context into a common check result.
    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        nodeID = try c.decodeIfPresent(String.self, forKey: .id)
        suite = try c.decodeIfPresent(CheckSuite.self, forKey: .checkSuite)
        name = try c.decodeIfPresent(String.self, forKey: .name) ?? c.decode(String.self, forKey: .context)
        status = try c.decodeIfPresent(String.self, forKey: .status) ?? "COMPLETED"
        conclusion = try c.decodeIfPresent(String.self, forKey: .conclusion) ?? c.decodeIfPresent(String.self, forKey: .state)
        url = try c.decodeIfPresent(URL.self, forKey: .detailsUrl) ?? c.decodeIfPresent(URL.self, forKey: .targetUrl)
    }
}
