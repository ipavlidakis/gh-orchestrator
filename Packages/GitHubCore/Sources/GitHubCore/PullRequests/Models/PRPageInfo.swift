/// The pagination metadata for a pull request's GraphQL connection.
public struct PRPageInfo: Decodable, Equatable, Sendable {
    public let hasNextPage: Bool
    public let endCursor: String?

    /// Creates pagination metadata for a connection.
    public init(hasNextPage: Bool, endCursor: String?) {
        self.hasNextPage = hasNextPage
        self.endCursor = endCursor
    }

    /// Returns the next cursor, or `nil` at the final page.
    ///
    /// - Parameter after: The cursor used to request the current page.
    /// - Throws: ``GitHubAPIClientError/invalidResponse(message:)`` if another page exists but its cursor is absent, empty, or repeats `after`.
    public func nextCursor(after: String? = nil) throws -> String? {
        guard hasNextPage else { return nil }
        guard let endCursor, !endCursor.isEmpty, endCursor != after else {
            throw GitHubAPIClientError.invalidResponse(message: "GitHub omitted the next page cursor. Retry loading this page.")
        }
        return endCursor
    }
}
