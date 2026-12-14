/// The pull request node and base and head commit IDs that identify a diff revision.
public struct PRDiffRevision: Decodable, Equatable, Sendable {
    public let id: String
    public let baseRefOid: String
    public let headRefOid: String
}
