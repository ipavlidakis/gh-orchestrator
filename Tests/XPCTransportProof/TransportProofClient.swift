#if XPC_TRANSPORT_PROOF
import Foundation
import os

#if !XPC_SESSION_PROOF
@main
#endif
struct TransportProofClient {
    struct Reply {
        let nonce: String
        let processID: Int32
        let build: String
    }

    #if !XPC_SESSION_PROOF
    static func main() {
        do {
            try TransportProofClient().run(arguments: Array(CommandLine.arguments.dropFirst()))
        } catch {
            FileHandle.standardError.write(Data("FAIL \(error.localizedDescription)\n".utf8))
            exit(EXIT_FAILURE)
        }
    }

    private func run(arguments: [String]) throws {
        guard let mode = arguments.first, arguments.count == 1,
              ["idle", "round-trip", "reconnect", "expect-client-rejection", "expect-service-rejection"].contains(mode)
        else {
            throw failure("Specify idle, round-trip, reconnect, expect-client-rejection or expect-service-rejection")
        }
        guard let peer = XPCPeerIdentity() else {
            throw failure("Missing or invalid XPC service signing configuration")
        }
        guard mode != "idle" else {
            print("PASS idle client-pid=\(getpid()) bundle=\(Bundle.main.bundlePath)")
            return
        }

        let interrupted = DispatchSemaphore(value: 0)
        let connection = connect(to: peer, interrupted: interrupted)
        defer { connection.invalidate() }
        if mode == "expect-client-rejection" || mode == "expect-service-rejection" {
            let expectedErrors = mode == "expect-service-rejection"
                ? [NSXPCConnectionCodeSigningRequirementFailure]
                : [NSXPCConnectionInterrupted, NSXPCConnectionInvalid]
            do {
                _ = try echo(on: connection)
            } catch let error as NSError where error.domain == NSCocoaErrorDomain
                && expectedErrors.contains(error.code) {
                print("PASS \(mode) client-pid=\(getpid()) error=\(error.domain)/\(error.code)")
                return
            }
            throw failure("Unexpected reply from the service")
        }

        let first = try echo(on: connection)
        try verify(first)
        if mode == "reconnect" {
            // The PID and executable path were just checked against this signed probe's helper.
            guard kill(first.processID, SIGKILL) == 0 else {
                throw failure("Could not terminate this probe's service (errno=\(errno))")
            }
            guard interrupted.wait(timeout: .now() + 10) == .success
            else {
                throw failure("Synthetic service did not terminate and interrupt the connection")
            }
            let second = try echo(on: connection, timeout: 45)
            try verify(second)
            guard second.processID != first.processID else {
                throw failure("The old service answered after termination")
            }
            print("PASS reconnect old-pid=\(first.processID) new-pid=\(second.processID)")
        }
    }

    private func connect(to peer: XPCPeerIdentity, interrupted: DispatchSemaphore) -> NSXPCConnection {
        let connection = NSXPCConnection(serviceName: peer.identifier)
        connection.setCodeSigningRequirement(peer.requirement)
        connection.remoteObjectInterface = NSXPCInterface(with: XPCTransportProbe.self)
        connection.interruptionHandler = { interrupted.signal() }
        connection.resume()
        return connection
    }
    #endif

    func echo(on connection: NSXPCConnection, timeout: TimeInterval = 10) throws -> Reply {
        let nonce = UUID().uuidString
        let completion = DispatchSemaphore(value: 0)
        let result = OSAllocatedUnfairLock<Result<Reply, Error>?>(initialState: nil)
        let proxy = connection.remoteObjectProxyWithErrorHandler { error in
            result.withLock { $0 = .failure(error) }
            completion.signal()
        } as? XPCTransportProbe
        guard let proxy else { throw failure("Could not construct XPC proxy") }

        proxy.echo(nonce) { echoed, pid, build in
            result.withLock { $0 = .success(Reply(nonce: echoed, processID: pid, build: build)) }
            completion.signal()
        }
        guard completion.wait(timeout: .now() + timeout) == .success,
              let outcome = result.withLock({ $0 })
        else {
            throw failure("Timed out waiting for the synthetic reply")
        }
        let reply = try outcome.get()
        guard reply.nonce == nonce else { throw failure("Synthetic reply nonce did not match") }
        return reply
    }

    func verify(_ reply: Reply) throws {
        let clientPID = getpid()
        guard let clientPath = executablePath(of: clientPID) else {
            throw failure("Could not locate the running probe executable")
        }
        // Launch Services can start the app from an App Translocation mount.
        // Resolve its helper in the running bundle and compare file identities.
        let runningBundle = URL(fileURLWithPath: clientPath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
        let service = runningBundle.appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc")
        let expected = Bundle(url: service)?.executableURL?.path
        let actual = executablePath(of: reply.processID)
        guard reply.processID != clientPID,
              let expected, let actual, isSameFile(actual, as: expected),
              reply.build == Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String
        else {
            throw failure("Service path, process or build did not match the probe app (pid=\(reply.processID), build=\(reply.build), path=\(actual ?? "unknown"), expected=\(expected ?? "unknown"))")
        }
        print("PASS round-trip client-pid=\(clientPID) service-pid=\(reply.processID) build=\(reply.build) path=\(actual)")
    }

    private func executablePath(of processID: Int32) -> String? {
        var buffer = [UInt8](repeating: 0, count: Int(MAXPATHLEN) * 4)
        guard proc_pidpath(processID, &buffer, UInt32(buffer.count)) > 0 else { return nil }
        return String(decoding: buffer.prefix { $0 != 0 }, as: UTF8.self)
    }

    private func isSameFile(_ actual: String, as expected: String) -> Bool {
        var actualMetadata = stat()
        var expectedMetadata = stat()
        return stat(actual, &actualMetadata) == 0 && stat(expected, &expectedMetadata) == 0
            && actualMetadata.st_dev == expectedMetadata.st_dev
            && actualMetadata.st_ino == expectedMetadata.st_ino
    }

    private func failure(_ description: String) -> NSError {
        NSError(domain: "XPCTransportProof", code: 1, userInfo: [NSLocalizedDescriptionKey: description])
    }
}
#endif
