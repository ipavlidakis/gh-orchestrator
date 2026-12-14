/// The merge method selected for a currently scheduled automatic merge.
public struct PRAutoMergeRequest: Decodable, Sendable {
    public let mergeMethod: PRMergeMethod
}
