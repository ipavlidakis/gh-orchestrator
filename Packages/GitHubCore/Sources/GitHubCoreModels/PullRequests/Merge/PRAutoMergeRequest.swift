/// The merge method selected for a currently scheduled automatic merge.
public struct PRAutoMergeRequest: Codable, Equatable, Sendable {
    public let mergeMethod: PRMergeMethod
}
