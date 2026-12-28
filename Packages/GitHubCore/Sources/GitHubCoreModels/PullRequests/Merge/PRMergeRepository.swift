/// The repository's merge settings and the authenticated viewer's permission.
public struct PRMergeRepository: Codable, Equatable, Sendable {
    public let mergeCommitAllowed: Bool
    public let squashMergeAllowed: Bool
    public let rebaseMergeAllowed: Bool
    public let autoMergeAllowed: Bool
    public let viewerPermission: String?
    /// Whether the repository is archived, and so read-only. Absent when the query did not ask.
    public private(set) var isArchived: Bool?

    /// Whether GitHub grants write, maintain, or admin access to the viewer.
    public var canWrite: Bool { ["WRITE", "MAINTAIN", "ADMIN"].contains(viewerPermission ?? "") }

    /// The merge strategies the repository allows.
    public var methods: [PRMergeMethod] {
        PRMergeMethod.allCases.filter { method in
            switch method {
            case .merge: mergeCommitAllowed
            case .squash: squashMergeAllowed
            case .rebase: rebaseMergeAllowed
            }
        }
    }
}
