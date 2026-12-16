import CryptoKit
import Foundation
import Network
import Synchronization

@main
struct LoopbackFixtureServer {
    private static let authorization = "Bearer fixture-token"
    private static let maximumHeaderBytes = 16 * 1024
    private static let maximumBodyBytes = 1024 * 1024
    private static let headerSeparator = Data([13, 10, 13, 10])
    private static let publicReleasePath = "/repos/ipavlidakis/gh-orchestrator/releases/latest"
    private static let publicRelease = Data(#"{"tag_name":"v999.0.0","html_url":"https://fixture.invalid/releases/v999.0.0","assets":[{"name":"Fixture.dmg","browser_download_url":"https://fixture.invalid/Fixture.dmg","size":8},{"name":"Fixture.dmg.sha256.txt","browser_download_url":"https://fixture.invalid/Fixture.dmg.sha256.txt","size":64}]}"#.utf8)
    private let transport: GitHubRequestBaselineTransport
    private let publicReleases = PublicReleases()

    private final class PublicReleases: Sendable {
        private let requestCount = Mutex(0)
        let reset = Int(Date().timeIntervalSince1970) + 60
        func next() -> Int {
            requestCount.withLock { count in
                count = min(count + 1, 4)
                return count
            }
        }
    }

    static func main() throws {
        let server = LoopbackFixtureServer(transport: try GitHubRequestBaselineTransport())
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: parameters)
        listener.newConnectionHandler = { connection in
            connection.start(queue: .global(qos: .userInitiated))
            server.receive(on: connection, buffer: Data())
        }
        listener.stateUpdateHandler = { [weak listener] state in
            switch state {
            case .ready:
                guard let port = listener?.port else { exit(EXIT_FAILURE) }
                let ready = "GH_BACKEND_FIXTURE_READY http://127.0.0.1:\(port.rawValue)\n"
                Self.diagnostic(["kind": "ready", "schemaVersion": 1, "clock": "CLOCK_UPTIME_RAW",
                                 "baseURL": "http://127.0.0.1:\(port.rawValue)"])
                FileHandle.standardOutput.write(Data(ready.utf8))
            case .failed(let error):
                FileHandle.standardError.write(Data("Fixture listener failed: \(error)\n".utf8))
                exit(EXIT_FAILURE)
            default:
                break
            }
        }
        listener.start(queue: .global(qos: .userInitiated))
        withExtendedLifetime(listener) { dispatchMain() }
    }

    private func receive(on connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 64 * 1024) { bytes, _, complete, error in
            guard error == nil else {
                if !buffer.isEmpty {
                    Self.response(Self.start(nil, on: connection), status: 400, bytes: 0)
                }
                connection.cancel()
                return
            }
            var input = buffer
            if let bytes { input.append(bytes) }
            if input.isEmpty && complete {
                connection.cancel()
                return
            }
            do {
                if let request = try Self.parse(input) {
                    let trace = Self.start(request, on: connection)
                    Task { await respond(to: request, trace: trace, on: connection) }
                } else if complete {
                    send(.badRequest, trace: Self.start(nil, on: connection), on: connection)
                } else {
                    receive(on: connection, buffer: input)
                }
            } catch {
                send(.badRequest, trace: Self.start(nil, on: connection), on: connection)
            }
        }
    }

    private func respond(to request: URLRequest, trace: String, on connection: NWConnection) async {
        if request.url?.path == Self.publicReleasePath {
            sendPublicRelease(for: request, trace: trace, on: connection)
            return
        }
        guard request.value(forHTTPHeaderField: "Authorization") == Self.authorization else {
            send(.unauthorized, trace: trace, on: connection)
            return
        }
        if request.url?.path == "/__fixture/approve-first-pr" {
            guard request.httpMethod == "POST", request.url?.query == nil, request.httpBody == nil else {
                send(.badRequest, trace: trace, on: connection)
                return
            }
            await transport.approveFirstPullRequest()
            send(.noContent, trace: trace, on: connection)
            return
        }
        if request.httpMethod == "POST", request.url?.path == "/repos/fixture/project/actions/jobs/1/rerun",
           request.url?.query == nil, request.httpBody == nil {
            send(.created, trace: trace, on: connection)
            return
        }
        do {
            let (body, response) = try await transport.data(for: request)
            guard let response = response as? HTTPURLResponse else {
                send(.notFound, trace: trace, on: connection)
                return
            }
            let status = "\(response.statusCode) \(HTTPURLResponse.localizedString(forStatusCode: response.statusCode))"
            let headers = response.allHeaderFields.compactMap { key, value -> String? in
                guard let key = key as? String, let value = value as? String else { return nil }
                return "\(key): \(value)"
            }
            Self.response(trace, status: response.statusCode, bytes: body.count, http: response)
            send(status, headers: headers, body: body, includesBody: response.statusCode != 304, on: connection)
        } catch {
            send(.notFound, trace: trace, on: connection)
        }
    }

    private func sendPublicRelease(for request: URLRequest, trace: String, on connection: NWConnection) {
        guard request.value(forHTTPHeaderField: "Authorization") == nil,
              request.value(forHTTPHeaderField: "Cookie") == nil else {
            send(.badRequest, trace: trace, on: connection)
            return
        }
        guard request.httpMethod == "GET", request.url?.query == nil, request.httpBody == nil,
              let url = request.url else {
            send(.badRequest, trace: trace, on: connection)
            return
        }
        let count = publicReleases.next()
        let throttled = count == 4
        let body = throttled ? Data(#"{"message":"fixture anonymous quota"}"#.utf8) : Self.publicRelease
        var headers = ["Cache-Control": "no-store", "X-RateLimit-Resource": "core", "X-RateLimit-Limit": "60",
                       "X-RateLimit-Used": throttled ? "60" : "\(count)", "X-RateLimit-Remaining": throttled ? "0" : "\(60 - count)",
                       "X-RateLimit-Reset": "\(publicReleases.reset)"]
        if throttled { headers["Retry-After"] = "60" }
        let status = throttled ? 429 : 200
        let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: headers)
        Self.response(trace, status: status, bytes: body.count, http: response)
        send(throttled ? "429 Too Many Requests" : "200 OK", headers: headers.map { "\($0.key): \($0.value)" },
             body: body, includesBody: true, on: connection)
    }

    private func send(_ status: Status, trace: String, on connection: NWConnection) {
        Self.response(trace, status: status.code, bytes: 0)
        send(status.rawValue, headers: ["Cache-Control: no-store"], includesBody: status != .noContent, on: connection)
    }

    private static func diagnostic(_ fields: [String: Any], at time: UInt64 = DispatchTime.now().uptimeNanoseconds) {
        var fields = fields
        fields["monotonicNs"] = time
        // A single short write keeps concurrent request records on separate lines.
        let body = try! JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys])
        FileHandle.standardError.write(Data("GH_BACKEND_FIXTURE_HTTP ".utf8) + body + Data([10]))
    }

    private static func start(_ request: URLRequest?, on connection: NWConnection) -> String {
        let began = DispatchTime.now().uptimeNanoseconds
        let id = UUID().uuidString
        let path = request?.url?.path
        var operation = "unclassified"
        var page = "first"
        var shape = ""
        if path == "/graphql", let body = request?.httpBody,
           let payload = try? JSONDecoder().decode(GraphQLShape.self, from: body) {
            let tokens = payload.query.split { !$0.isLetter && !$0.isNumber && $0 != "_" }
            if tokens.count >= 2, ["query", "mutation"].contains(tokens[0]), tokens[1].count <= 80,
               tokens[1].utf8.allSatisfy({ $0 < 128 }) {
                operation = String(tokens[1])
                shape = digest(payload.query)
                if payload.variables?.cursor != nil || payload.variables?.after != nil { page = "continuation" }
            }
        } else if let path, path.hasPrefix("/repos/fixture/project/") || path == "/__fixture/approve-first-pr" || path == publicReleasePath {
            operation = path
            if let url = request?.url {
                shape = digest(URLComponents(url: url, resolvingAgainstBaseURL: false)?.percentEncodedQuery ?? "")
            }
            if let url = request?.url,
               let value = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?
                .first(where: { $0.name == "page" })?.value,
               let number = Int(value) {
                page = String(number)
            }
        }
        let peerIsLoopback: Bool
        if case let .hostPort(host, _) = connection.endpoint {
            peerIsLoopback = host == .ipv4(IPv4Address("127.0.0.1")!)
        } else {
            peerIsLoopback = false
        }
        var fields: [String: Any] = ["kind": "start", "id": id, "method": request?.httpMethod ?? "unclassified",
                                     "operation": operation, "page": page, "shapeSHA256": shape, "peerIsLoopback": peerIsLoopback]
        if let request, path == "/graphql", let body = request.httpBody,
           let engine = request.value(forHTTPHeaderField: "X-GHOrchestrator-Fixture-Dashboard-Engine"),
           engine == "swift" || engine == "rust" {
            fields["dashboardEngine"] = engine
            fields["requestSHA256"] = Self.digest(body)
        }
        diagnostic(fields, at: began)
        return id
    }

    private static func digest(_ value: String) -> String {
        digest(Data(value.utf8))
    }

    private static func digest(_ value: Data) -> String {
        SHA256.hash(data: value).map { String(format: "%02x", $0) }.joined()
    }

    private static func response(_ id: String, status: Int, bytes: Int, http: HTTPURLResponse? = nil) {
        var fields: [String: Any] = ["kind": "response", "id": id, "statusCode": status, "decodedResponseBytes": bytes]
        if let http, let resource = http.value(forHTTPHeaderField: "X-RateLimit-Resource"),
           let limit = http.value(forHTTPHeaderField: "X-RateLimit-Limit").flatMap(Int.init),
           let used = http.value(forHTTPHeaderField: "X-RateLimit-Used").flatMap(Int.init),
           let remaining = http.value(forHTTPHeaderField: "X-RateLimit-Remaining").flatMap(Int.init),
           let reset = http.value(forHTTPHeaderField: "X-RateLimit-Reset").flatMap(Int.init) {
            fields["quota"] = ["resource": resource, "unit": resource == "graphql" ? "points" : "requests",
                               "limit": limit, "used": used, "remaining": remaining, "resetEpochSeconds": reset]
        }
        diagnostic(fields)
    }

    private struct GraphQLShape: Decodable {
        let query: String
        let variables: Variables?

        struct Variables: Decodable {
            let cursor: String?
            let after: String?
        }
    }

    private func send(
        _ status: String, headers: [String] = [], body: Data = Data(), includesBody: Bool, on connection: NWConnection
    ) {
        // Preserve the reference transport's headers on GitHub fixture responses.
        // The signed probe disables URLSession caching and uses GitHubCore validators.
        var lines = ["HTTP/1.1 \(status)", "Connection: close"]
        lines += headers.sorted()
        if includesBody {
            lines += ["Content-Length: \(body.count)", "Content-Type: application/json"]
        }
        var reply = Data((lines.joined(separator: "\r\n") + "\r\n\r\n").utf8)
        reply.append(body)
        connection.send(content: reply, completion: .contentProcessed { _ in connection.cancel() })
    }

    private static func parse(_ data: Data) throws -> URLRequest? {
        guard let separator = data.range(of: headerSeparator) else {
            guard data.count <= maximumHeaderBytes else { throw InvalidRequest() }
            return nil
        }
        guard separator.lowerBound <= maximumHeaderBytes,
              let text = String(data: data[..<separator.lowerBound], encoding: .utf8)
        else { throw InvalidRequest() }
        let lines = text.components(separatedBy: "\r\n")
        let start = lines[0].split(separator: " ")
        guard start.count == 3, start[0] == "GET" || start[0] == "POST", start[2] == "HTTP/1.1",
              start[1].hasPrefix("/"), !start[1].hasPrefix("//"),
              let url = URL(string: "https://api.example.test\(start[1])"),
              url.host == "api.example.test", url.fragment == nil
        else { throw InvalidRequest() }

        var headers: [String: String] = [:]
        for line in lines.dropFirst() {
            let fields = line.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
            guard fields.count == 2, !fields[0].isEmpty else { throw InvalidRequest() }
            let name = fields[0].lowercased()
            guard headers[name] == nil else { throw InvalidRequest() }
            headers[name] = fields[1].trimmingCharacters(in: .whitespaces)
        }
        guard headers["transfer-encoding"] == nil,
              let size = Int(headers["content-length"] ?? "0"), (0...maximumBodyBytes).contains(size)
        else { throw InvalidRequest() }

        let end = separator.upperBound + size
        guard data.count <= end else { throw InvalidRequest() }
        guard data.count == end else { return nil }
        var request = URLRequest(url: url)
        request.httpMethod = String(start[0])
        request.allHTTPHeaderFields = headers
        if size > 0 { request.httpBody = Data(data[separator.upperBound..<end]) }
        return request
    }

    private struct InvalidRequest: Error {}

    private enum Status: String {
        case created = "201 Created"
        case noContent = "204 No Content"
        case badRequest = "400 Bad Request"
        case unauthorized = "401 Unauthorized"
        case notFound = "404 Not Found"

        var code: Int {
            switch self {
            case .created: 201
            case .noContent: 204
            case .badRequest: 400
            case .unauthorized: 401
            case .notFound: 404
            }
        }
    }
}
