/// The assignees, labels and milestone of a pull request after a confirmed change.
public struct PRMetadata: Codable, Equatable, Sendable {
    public let id: String
    public let assignees: PRConnection<PRReviewer>
    public let labels: PRConnection<PRLabel>
    public let milestone: PRMilestone?
}
