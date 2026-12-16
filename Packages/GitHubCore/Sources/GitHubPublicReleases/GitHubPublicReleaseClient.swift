import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCoreHTTP
import GitHubCoreModels

/// Reads public release metadata using a dedicated anonymous request context.
public actor GitHubPublicReleaseClient {
    private let executor: GitHubRequestExecutor
    private let apiBaseURL: URL
    private let policy = GitHubReadPolicy.standard
    private var cache = GitHubConditionalReadCache<GitHubRepository>(policy: .standard)
    private var throttle: GitHubRateLimitError?

    /// The default transport uses an ephemeral session without cookies, stored credentials or a system URL cache.
    public init(
        transport: (any GitHubHTTPTransport)? = nil,
        apiBaseURL: URL = URL(string: "https://api.github.com")!,
        now: @escaping @Sendable () -> Date = { Date() },
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        executor = GitHubRequestExecutor(
            transport: transport ?? Self.anonymousTransport(), now: now, metricsRecorder: metricsRecorder
        )
        self.apiBaseURL = apiBaseURL
    }

    /// Returns the latest public release for the supplied repository.
    public func latestPublicRelease(in repository: GitHubRepository) async throws -> GitHubRelease {
        let startedAt = executor.now()
        if let throttle, throttle.retryAt > startedAt { throw GitHubAPIClientError.rateLimited(throttle) }
        let url = apiBaseURL.appending(path: "repos/\(repository.fullName)/releases/latest")
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpShouldHandleCookies = false
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        let previous = cache.entry(for: repository, now: startedAt)
        previous?.applyValidator(to: &request)
        var didRetry = false
        while true {
            try Task.checkCancellation()
            let response = try await executor.send(request, operation: "latestPublicRelease")
            try Task.checkCancellation()
            do {
                let data = try resolve(response, repository: repository, previous: previous)
                return try GitHubJSONDecoder().decode(GitHubRelease.self, from: data)
            } catch let GitHubAPIClientError.rateLimited(limit) {
                if limit.retryAt >= (throttle?.retryAt ?? .distantPast) { throttle = limit }
                let delay = (throttle ?? limit).retryAt.timeIntervalSince(executor.now())
                guard !didRetry, let maximum = policy.maximumRetryDelay, delay <= maximum else {
                    throw GitHubAPIClientError.rateLimited(limit)
                }
                didRetry = true
                if delay > 0 { try await Task.sleep(for: .seconds(delay)) }
                if let throttle, throttle.retryAt > executor.now() { throw GitHubAPIClientError.rateLimited(throttle) }
            }
        }
    }

    private func resolve(
        _ response: GitHubRequestExecutor.Response, repository: GitHubRepository,
        previous: GitHubConditionalReadCache<GitHubRepository>.Entry?
    ) throws -> Data {
        let status = response.http.statusCode
        if status == 304 {
            guard let previous else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub returned 304 without a cached representation.")
            }
            cache.store(previous.data, response: response.http, for: repository, revalidating: previous, now: executor.now())
            return previous.data
        }
        if [401, 403, 404, 410].contains(status) { cache.remove(repository) }
        let data = try executor.validatedData(from: response)
        if status == 200 {
            cache.store(data, response: response.http, for: repository, revalidating: nil, now: executor.now())
        }
        return data
    }

    private static func anonymousTransport() -> URLSessionGitHubHTTPTransport {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        return URLSessionGitHubHTTPTransport(session: URLSession(configuration: configuration))
    }
}
