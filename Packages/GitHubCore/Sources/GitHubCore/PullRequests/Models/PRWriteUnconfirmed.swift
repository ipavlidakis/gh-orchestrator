import Foundation

/// A pull request mutation may have succeeded, but GitHub did not confirm the result.
/// Reconcile with a fresh read before offering any retry that could duplicate the write.
public struct PRWriteUnconfirmed: LocalizedError, Sendable {
    let reason: String?

    public var errorDescription: String? {
        ["GitHub did not confirm this action. Check the current state on GitHub before trying again.", reason]
            .compactMap { $0 }.joined(separator: " ")
    }
}
