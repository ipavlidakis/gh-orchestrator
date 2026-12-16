/// The search inputs for a collapsed dashboard listing.
public struct DashboardListingRequest: Equatable, Sendable {
    /// The repositories and relationship to the authenticated user that define the search.
    public enum Category: Equatable, Sendable {
        /// Open pull requests authored by the authenticated user across accessible repositories.
        case authored
        /// Open pull requests requesting a review from the authenticated user across accessible repositories.
        case reviewRequested
        /// Open pull requests in the supplied repositories.
        case observedRepositories([GitHubRepository])
    }

    public let category: Category
    /// The maximum number of matches per page, clamped to GitHub's 1–100 range.
    public let pageSize: Int

    /// Creates a listing request for the given category and page size.
    public init(category: Category, pageSize: Int) {
        self.category = category
        self.pageSize = min(max(pageSize, 1), 100)
    }
}
