/// Reads the accessible, collapsed rows of the GitHub dashboard.
public protocol DashboardBackend: Sendable {
    /// Returns rows and any scoped access warnings from all requested search pages.
    ///
    /// Return at most one row per pull request. Independent implementations can issue
    /// references within their own authorization scope using ``DashboardRevisionReference/Issuer``.
    /// The observed category returns an empty listing without credentials or network access
    /// when its repository list is empty. Cancellation and complete request failures throw.
    func loadDashboard(_ request: DashboardListingRequest) async throws -> DashboardListing
}
