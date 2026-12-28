/// A pull request's entry in one project.
public struct PRProjectItem: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let isArchived: Bool
    public let project: PRProject
    /// The item's Status, or `nil` when it has none.
    public let fieldValueByName: StatusValue?

    /// The selected Status option.
    public struct StatusValue: Codable, Equatable, Sendable {
        public let optionId: String?
    }
}
