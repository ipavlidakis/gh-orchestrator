/// The combined status of a pull request's checks and commit status contexts.
public enum CheckRollupState: String, Codable, CaseIterable, Sendable {
    /// No combined status is available.
    case none
    /// The current head verdict could not be verified.
    case unavailable
    /// The checks are still pending.
    case pending
    /// The reported checks have passed.
    case passing
    /// The reported checks include a failure.
    case failing
}
