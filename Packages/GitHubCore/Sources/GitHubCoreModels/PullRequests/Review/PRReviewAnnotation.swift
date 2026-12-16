/// A Markdown annotation on one line or range from the reviewed diff.
public struct PRReviewAnnotation: Codable, Hashable, Sendable {
    public let selection: PRDiffLineSelection
    public let body: String

    /// Supply a valid selection and a nonblank body.
    public init(selection: PRDiffLineSelection, body: String) {
        self.selection = selection
        self.body = body
    }
}
