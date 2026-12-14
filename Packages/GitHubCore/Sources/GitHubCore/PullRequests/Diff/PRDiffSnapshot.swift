/// One page of changed files for a particular base and head revision.
public struct PRDiffSnapshot: Codable, Equatable, Sendable {
    public let id: String
    public let baseRefOid: String
    public let headRefOid: String
    public let changedFiles: Int
    public let files: PRConnection<PRDiffFile>
    /// The revision to retain when applying changes against this file page.
    public var revision: PRDiffRevision { PRDiffRevision(id: id, baseRefOid: baseRefOid, headRefOid: headRefOid) }
}
