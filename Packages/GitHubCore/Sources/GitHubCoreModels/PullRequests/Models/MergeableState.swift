/// Whether GitHub can merge a pull request's head into its base branch without conflicts.
public enum MergeableState: String, Codable, CaseIterable, Sendable {
    /// GitHub found merge conflicts between the head and base branches.
    case conflicting = "CONFLICTING"
    /// GitHub determined it can merge the changes without conflicts.
    case mergeable = "MERGEABLE"
    /// GitHub has yet to determine whether the branches conflict.
    case unknown = "UNKNOWN"
}
