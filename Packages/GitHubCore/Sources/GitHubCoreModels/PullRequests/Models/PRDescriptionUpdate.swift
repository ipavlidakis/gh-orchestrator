/// The Markdown and rendered HTML GitHub returned after a description edit.
public struct PRDescriptionUpdate: Codable, Equatable, Sendable {
    public let id: String
    public let body: String
    public let bodyHTML: String

    package init(id: String, body: String, bodyHTML: String) {
        self.id = id
        self.body = body
        self.bodyHTML = bodyHTML
    }
}
