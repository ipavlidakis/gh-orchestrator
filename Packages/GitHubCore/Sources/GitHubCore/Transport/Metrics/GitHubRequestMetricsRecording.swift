import Foundation

/// Receives request diagnostics from the configured client.
public protocol GitHubRequestMetricsRecording: Sendable {
    /// Records a request outcome and any rate-limit counters GitHub returned.
    func record(_ request: GitHubRequestRecord) async
}
