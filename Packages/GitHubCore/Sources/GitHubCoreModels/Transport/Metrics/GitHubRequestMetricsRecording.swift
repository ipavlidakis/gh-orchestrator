import Foundation

/// Receives request diagnostics from the configured client.
public protocol GitHubRequestMetricsRecording: Sendable {
    /// Records a request outcome and any rate-limit counters GitHub returned.
    ///
    /// Check `GitHubRequestRecord/isFromCurrentSession` when publishing current-session
    /// diagnostics. A transport may complete after the issuing session is retired.
    func record(_ request: GitHubRequestRecord) async
}
