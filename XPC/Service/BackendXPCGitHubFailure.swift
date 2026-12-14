import GitHubCore

enum BackendXPCGitHubFailure {
    /// Preserves the shared authentication and throttle boundaries without exporting raw GitHub messages.
    static func shared(_ error: GitHubAPIClientError) -> BackendXPCFailure? {
        switch error {
        case .missingSession, .requestFailed(401, _):
            return .signedOut
        case .rateLimited(let limit):
            let bucket: BackendXPCThrottle.Bucket
            if limit.kind == .secondary {
                bucket = .secondary
            } else if limit.resource == "graphql" || limit.statusCode == 200 {
                bucket = .graphQL
            } else {
                bucket = .rest
            }
            return .throttled(.init(bucket: bucket, retryAt: limit.retryAt))
        default:
            return nil
        }
    }
}
