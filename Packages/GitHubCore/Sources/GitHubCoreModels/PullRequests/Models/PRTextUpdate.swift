/// The title and description GitHub returned after a pull request edit.
public struct PRTextUpdate: Codable, Equatable, Sendable {
    public let id: String
    public let title: String
    public let body: String
    public let bodyHTML: String

    package init(id: String, title: String, body: String, bodyHTML: String) {
        self.id = id
        self.title = title
        self.body = body
        self.bodyHTML = bodyHTML
    }
}
