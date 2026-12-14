/// The Markdown and rendered HTML GitHub returned after a description edit.
public struct PRDescriptionUpdate: Codable, Equatable, Sendable {
    public let id: String
    public let body: String
    public let bodyHTML: String
}
