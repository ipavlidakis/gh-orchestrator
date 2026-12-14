import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

@MainActor
struct GitHubReadFixture {
    let clock = Clock()
    let credentials = Credentials()

    func client(
        _ transport: any GitHubHTTPTransport,
        policy: GitHubReadPolicy = .standard,
        metrics: (any GitHubRequestMetricsRecording)? = nil,
        sleep: (@Sendable (Duration) async throws -> Void)? = nil,
        credentialSource: (any GitHubCredentialSource)? = nil
    ) -> GitHubClient {
        GitHubClient(
            transport: transport,
            credentialSource: credentialSource ?? credentials,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: clock.now,
            metricsRecorder: metrics,
            readPolicy: policy,
            sleep: sleep ?? clock.sleep
        )
    }

    func eventually(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(2)
        while await !condition() {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(1))
        }
    }

    struct User: Decodable, Equatable, Sendable {
        let login: String
    }

    final class Credentials: GitHubCredentialSource, @unchecked Sendable {
        private let lock = NSLock()
        private var session: GitHubSession? = GitHubSession(
            accessToken: "first-token", tokenType: "Bearer", username: "fixture"
        )

        func loadSession() throws -> GitHubSession? {
            lock.withLock { session }
        }

        func use(token: String, login: String = "fixture") {
            replace(with: GitHubSession(accessToken: token, tokenType: "Bearer", username: login))
        }

        func replace(with value: GitHubSession?) {
            lock.withLock { session = value }
        }
    }

    final class Clock: @unchecked Sendable {
        private let lock = NSLock()
        private var date = Date(timeIntervalSince1970: 1_000)
        private var delays: [Duration] = []

        func now() -> Date { lock.withLock { date } }

        func advance(by seconds: TimeInterval) {
            lock.withLock { date.addTimeInterval(seconds) }
        }

        func sleep(_ duration: Duration) async throws {
            try Task.checkCancellation()
            let components = duration.components
            lock.withLock {
                delays.append(duration)
                date.addTimeInterval(Double(components.seconds) + Double(components.attoseconds) / 1e18)
            }
        }

        func recordedDelays() -> [Duration] { lock.withLock { delays } }
    }

    /// Simulates a transport that can finish even after its sending task is cancelled.
    actor GatedTransport: GitHubHTTPTransport {
        private(set) var requests: [URLRequest] = []
        private var pending: [Int: CheckedContinuation<GitHubAPIFixture.Transport.Reply, any Error>] = [:]
        private var closed = false

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            guard !closed else { throw CancellationError() }
            let index = requests.count
            requests.append(request)
            let reply = try await withCheckedThrowingContinuation { pending[index] = $0 }
            let url = try XCTUnwrap(request.url)
            let response = try XCTUnwrap(HTTPURLResponse(
                url: url, statusCode: reply.statusCode, httpVersion: nil, headerFields: reply.headers
            ))
            return (reply.data, response)
        }

        func complete(_ index: Int, with reply: GitHubAPIFixture.Transport.Reply) throws {
            try XCTUnwrap(pending.removeValue(forKey: index)).resume(returning: reply)
        }

        func close() {
            closed = true
            for response in pending.values { response.resume(throwing: CancellationError()) }
            pending.removeAll()
        }
    }
}
