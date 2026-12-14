/// An immediate merge or a change to the pull request's automatic merge settings.
public enum PRMergeAction: Codable, Equatable, Sendable {
    /// Merges the pull request immediately if GitHub permits the action.
    case merge
    /// Schedules the merge when GitHub's requirements are met.
    case enableAutoMerge
    /// Cancels a scheduled automatic merge.
    case disableAutoMerge
}
