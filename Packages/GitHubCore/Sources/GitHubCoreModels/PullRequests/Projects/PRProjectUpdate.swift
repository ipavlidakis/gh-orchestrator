/// A confirmed change to a pull request's entry in one project.
public struct PRProjectUpdate: Codable, Equatable, Sendable {
    public let projectID: String
    /// The current entry, or `nil` after its removal.
    public let item: PRProjectItem?
}
