#if canImport(Network)
import Foundation
import Network
import os
import Testing
@testable import GitHubCore

struct ActionsLogURLSessionTests {
    @Test
    func productionSessionRejectsAutomaticRedirectAndRetainsOnlyBoundedBytes() async throws {
        let server = try LocalLogFixture()
        defer { server.stop() }
        let port = try await server.start()
        let root = try #require(URL(string: "http://127.0.0.1:\(port)"))
        let transport = URLSessionGitHubHTTPTransport(session: .shared)
        var original = URLRequest(url: root.appendingPathComponent("redirect"))
        original.setValue("Bearer fixture", forHTTPHeaderField: "Authorization")
        let redirect = try await transport.actionsLogResponse(for: original, limit: 0)
        #expect(redirect.response.statusCode == 302)
        #expect(redirect.bytes.isEmpty)
        #expect(server.paths.withLock { $0 } == ["/redirect"])

        let response = try await transport.actionsLogResponse(
            for: URLRequest(url: root.appendingPathComponent("body")), limit: 65_536
        )
        #expect(response.response.statusCode == 200)
        #expect(response.isTruncated && response.bytes.count == 65_536)
        #expect(server.paths.withLock { $0 } == ["/redirect", "/body"])
        #expect(!server.bodyHasCredentialHeader.withLock { $0 })
    }
    @Test
    func productionSessionCancelsAnInProgressRequest() async throws {
        let server = try LocalLogFixture()
        defer { server.stop() }
        let port = try await server.start()
        let url = try #require(URL(string: "http://127.0.0.1:\(port)/hold"))
        let transport = URLSessionGitHubHTTPTransport(session: .shared)
        let read = Task { try await transport.actionsLogResponse(for: URLRequest(url: url), limit: 65_536) }
        defer { read.cancel() }

        let deadline = ContinuousClock.now + .seconds(5)
        while !server.paths.withLock({ $0.contains("/hold") }) {
            try #require(ContinuousClock.now < deadline, "The network request did not reach the fixture")
            try await Task.sleep(for: .milliseconds(5))
        }
        read.cancel()
        await #expect(throws: CancellationError.self) { _ = try await read.value }
    }
}

private final class LocalLogFixture: Sendable {
    private let listener: NWListener
    let paths = OSAllocatedUnfairLock(initialState: [String]())
    let bodyHasCredentialHeader = OSAllocatedUnfairLock(initialState: false)
    private let held = OSAllocatedUnfairLock<NWConnection?>(initialState: nil)
    private let queue = DispatchQueue(label: "ActionsLogFixture")

    init() throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        listener = try NWListener(using: parameters)
    }

    func start() async throws -> UInt16 {
        let (ports, continuation) = AsyncThrowingStream<UInt16, Error>.makeStream()
        listener.stateUpdateHandler = { [weak listener] state in
            if case .ready = state, let port = listener?.port?.rawValue {
                continuation.yield(port)
                continuation.finish()
            } else if case .failed(let error) = state {
                continuation.finish(throwing: error)
            }
        }
        listener.newConnectionHandler = { [weak self] connection in
            guard let self else { connection.cancel(); return }
            connection.start(queue: queue)
            receiveRequest(connection)
        }
        listener.start(queue: queue)
        for try await port in ports { return port }
        throw CancellationError()
    }

    func stop() {
        listener.cancel()
        held.withLock { connection in
            connection?.cancel()
            connection = nil
        }
    }

    private func receiveRequest(_ connection: NWConnection, prefix: Data = Data()) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) { [self] data, _, done, error in
            guard error == nil, let data else { connection.cancel(); return }
            let request = prefix + data
            guard request.count < 8192 else { connection.cancel(); return }
            let header = String(decoding: request, as: UTF8.self)
            guard header.contains("\r\n\r\n") else {
                if done { connection.cancel() } else { receiveRequest(connection, prefix: request) }
                return
            }
            let path = header.split(separator: " ").dropFirst().first.map(String.init) ?? ""
            paths.withLock { $0.append(path) }
            if path == "/redirect" {
                let location = "http://127.0.0.1:\(listener.port!.rawValue)/unexpected"
                send(
                    "HTTP/1.1 302 Found\r\nLocation: \(location)\r\nSet-Cookie: fixture=ignored\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    body: Data(), via: connection
                )
            } else if path == "/hold" {
                held.withLock { $0 = connection }
            } else {
                let lower = header.lowercased()
                bodyHasCredentialHeader.withLock { $0 = lower.contains("\nauthorization:") || lower.contains("\ncookie:") }
                send(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 200000\r\nConnection: close\r\n\r\n",
                    body: Data(repeating: 65, count: 200_000), via: connection
                )
            }
        }
    }

    private func send(_ headers: String, body: Data, via connection: NWConnection) {
        connection.send(content: Data(headers.utf8) + body, completion: .contentProcessed { _ in connection.cancel() })
    }
}
#endif
