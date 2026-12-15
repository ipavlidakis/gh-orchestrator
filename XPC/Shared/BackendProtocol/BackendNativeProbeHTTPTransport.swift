#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
import Foundation
import GitHubCore

/// This transport exists only in the signed fixture build and has no live-network path.
struct BackendNativeProbeHTTPTransport: GitHubHTTPTransport {
    static let authorization = "Bearer fixture-token"
#if BACKEND_NATIVE_PROBE
    @TaskLocal static var dashboardEngine: BackendXPCDashboardEngine?
#endif

    private let session: URLSession

#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
    init() {
        session = Self.makeSession()
    }
#else
    private let appEndpoint: URL?
#if BACKEND_NATIVE_PROBE
    private let publicReleasePath: String?

    init(appEndpoint: URL? = nil, publicReleasePath: String? = nil) {
        self.appEndpoint = appEndpoint
        self.publicReleasePath = publicReleasePath
        session = Self.makeSession()
    }
#else
    init(appEndpoint: URL? = nil) {
        self.appEndpoint = appEndpoint
        session = Self.makeSession()
    }
#endif
#endif

    private static func makeSession() -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.urlCache = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.connectionProxyDictionary = [:]
        return URLSession(configuration: configuration, delegate: NoRedirects(), delegateQueue: nil)
    }

    static func endpoint(_ url: URL) -> URLComponents? {
        guard let value = URLComponents(url: url, resolvingAgainstBaseURL: false),
              value.scheme == "http", value.host == "127.0.0.1",
              let port = value.port, (1...65535).contains(port),
              value.user == nil, value.password == nil, value.path.isEmpty,
              value.query == nil, value.fragment == nil else { return nil }
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        guard value.percentEncodedHost == "127.0.0.1" else { return nil }
#endif
        return value
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        let endpoint = try BackendXPCSessionContext.current?.fixtureEndpoint()
#else
        let endpoint = try appEndpoint ?? BackendXPCSessionContext.current?.fixtureEndpoint()
#endif
        guard let endpoint, var target = Self.endpoint(endpoint),
              let original = request.url.flatMap({ URLComponents(url: $0, resolvingAgainstBaseURL: false) }),
              original.scheme == "https", original.host == "api.github.com", original.port == nil,
              original.user == nil, original.password == nil, original.fragment == nil else {
            throw URLError(.unsupportedURL)
        }
        let authorization = request.value(forHTTPHeaderField: "Authorization")
#if BACKEND_NATIVE_PROBE
        if appEndpoint != nil, original.percentEncodedPath == publicReleasePath {
            guard authorization == nil, request.value(forHTTPHeaderField: "Cookie") == nil,
                  request.httpMethod == "GET", request.httpBody == nil, original.query == nil else {
                throw URLError(.unsupportedURL)
            }
        } else {
            guard authorization == Self.authorization else { throw URLError(.unsupportedURL) }
        }
#else
        guard authorization == Self.authorization else { throw URLError(.unsupportedURL) }
#endif
        target.percentEncodedPath = original.percentEncodedPath
        target.percentEncodedQuery = original.percentEncodedQuery
        guard let url = target.url else { throw URLError(.unsupportedURL) }
        var fixture = request
        fixture.url = url
#if BACKEND_NATIVE_PROBE
        if let engine = Self.dashboardEngine {
            fixture.setValue(engine.rawValue, forHTTPHeaderField: "X-GHOrchestrator-Fixture-Dashboard-Engine")
        }
#endif
        return try await session.data(for: fixture)
    }

    private final class NoRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(
            _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
        ) {
            completionHandler(nil)
        }
    }
}
#endif
