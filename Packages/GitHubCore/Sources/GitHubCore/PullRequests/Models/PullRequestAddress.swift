import Foundation

/// Identifies a pull request by repository and repository-local number.
public struct PullRequestAddress: Hashable, Sendable {
    public let repository: GitHubRepository
    public let number: Int

    /// Creates an address for a positive pull request number.
    public init?(repository: GitHubRepository, number: Int) {
        guard number > 0 else { return nil }
        self.repository = repository
        self.number = number
    }

    /// Parses a pull request address from an HTTPS URL on the supplied host.
    ///
    /// The URL may include a pull request subpage or fragment.
    public init?(url: URL, host: String) {
        let parts = url.path.split(separator: "/")
        guard url.scheme == "https", url.host?.lowercased() == host.lowercased(),
              url.user == nil, url.password == nil, url.port == nil,
              parts.count >= 4, parts[2] == "pull",
              let number = Int(parts[3]),
              parts[0].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }),
              parts[1].allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "-_.".contains($0)) }),
              let repository = GitHubRepository(owner: String(parts[0]).lowercased(), name: String(parts[1]).lowercased())
        else { return nil }
        self.init(repository: repository, number: number)
    }
}
