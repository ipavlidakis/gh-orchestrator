import Foundation
import Network

@main
struct LoopbackFixtureServer {
    private static let authorization = "Bearer fixture-token"
    private static let maximumHeaderBytes = 16 * 1024
    private static let maximumBodyBytes = 1024 * 1024
    private static let headerSeparator = Data([13, 10, 13, 10])
    private let transport: GitHubRequestBaselineTransport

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
                    Task { await respond(to: request, on: connection) }
                } else if complete {
                    send(.badRequest, on: connection)
                } else {
                    receive(on: connection, buffer: input)
                }
            } catch {
                send(.badRequest, on: connection)
            }
        }
    }

    private func respond(to request: URLRequest, on connection: NWConnection) async {
        guard request.value(forHTTPHeaderField: "Authorization") == Self.authorization else {
            send(.unauthorized, on: connection)
            return
        }
        if request.url?.path == "/__fixture/approve-first-pr" {
            guard request.httpMethod == "POST", request.url?.query == nil, request.httpBody == nil else {
                send(.badRequest, on: connection)
                return
            }
            await transport.approveFirstPullRequest()
            send(.noContent, on: connection)
            return
        }
        do {
            let (body, response) = try await transport.data(for: request)
            guard let response = response as? HTTPURLResponse else {
                send(.notFound, on: connection)
                return
            }
            let status = "\(response.statusCode) \(HTTPURLResponse.localizedString(forStatusCode: response.statusCode))"
            let headers = response.allHeaderFields.compactMap { key, value -> String? in
                guard let key = key as? String, let value = value as? String else { return nil }
                return "\(key): \(value)"
            }
            send(status, headers: headers, body: body, includesBody: response.statusCode != 304, on: connection)
        } catch {
            send(.notFound, on: connection)
        }
    }

    private func send(_ status: Status, on connection: NWConnection) {
        send(status.rawValue, includesBody: status != .noContent, on: connection)
    }

    private func send(
        _ status: String, headers: [String] = [], body: Data = Data(), includesBody: Bool, on connection: NWConnection
    ) {
        var lines = ["HTTP/1.1 \(status)", "Connection: close", "Cache-Control: no-store"]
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
        case noContent = "204 No Content"
        case badRequest = "400 Bad Request"
        case unauthorized = "401 Unauthorized"
        case notFound = "404 Not Found"
    }
}
