/// Identifies a displayed pull request head and the client session that listed it.
public struct DashboardPullRequestRevision: Hashable, Sendable {
    /// The repository and pull request number.
    public let address: PullRequestAddress
    /// The listed head commit, if GitHub supplied it.
    public let headOID: String?
    package let readCoordinator: ObjectIdentifier
    package let generation: UInt64

    package init(address: PullRequestAddress, headOID: String?, readCoordinator: ObjectIdentifier, generation: UInt64) {
        self.address = address
        self.headOID = Self.normalizedHeadOID(headOID)
        self.readCoordinator = readCoordinator
        self.generation = generation
    }

    package static func normalizedHeadOID(_ headOID: String?) -> String? {
        guard let headOID, [40, 64].contains(headOID.count),
              headOID.allSatisfy({ $0.isASCII && $0.isHexDigit }) else { return nil }
        return headOID.lowercased()
    }
}
