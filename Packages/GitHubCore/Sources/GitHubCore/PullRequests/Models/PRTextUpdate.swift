/// The title and description GitHub returned after a pull request edit.
public struct PRTextUpdate: Codable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let body: String
    public let bodyHTML: String
}
