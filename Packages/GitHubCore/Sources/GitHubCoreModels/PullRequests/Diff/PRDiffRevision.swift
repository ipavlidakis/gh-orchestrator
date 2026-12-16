/// The pull request node and base and head commit IDs that identify a diff revision.
public struct PRDiffRevision: Codable, Equatable, Sendable {
    public let id: String
    public let baseRefOid: String
    public let headRefOid: String

    package init(id: String, baseRefOid: String, headRefOid: String) {
        self.id = id
        self.baseRefOid = baseRefOid
        self.headRefOid = headRefOid
    }
}
