/// The commit strategy GitHub uses when merging a pull request.
public enum PRMergeMethod: String, Codable, CaseIterable, Sendable {
    case merge = "MERGE"
    case squash = "SQUASH"
    case rebase = "REBASE"
}
