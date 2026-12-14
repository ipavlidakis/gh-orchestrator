/// Describes an access error for a dashboard search row or field.
public struct DashboardAccessWarning: Hashable, Sendable {
    /// A field that was unavailable according to GitHub's search diagnostics.
    public enum Field: Hashable, Sendable {
        case headOID
        case checkVerdict
    }

    /// The location in the listing affected by the warning. Pages and row indices start at zero.
    public enum Scope: Hashable, Sendable {
        /// GitHub excluded the row, so its repository and pull request number are unknown.
        case searchRow(page: Int, index: Int)
        /// GitHub reported a field error. The address is available if GitHub returned the row.
        case field(page: Int, index: Int, address: PullRequestAddress?, field: Field)
    }

    public let scope: Scope
    public let message: String

    /// Creates an access warning for an unavailable row or field.
    public init(scope: Scope, message: String) {
        self.scope = scope
        self.message = message
    }
}
