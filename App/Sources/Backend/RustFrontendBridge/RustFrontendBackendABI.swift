import Foundation

typealias RustFrontendBackendCallback = @convention(c) (
    UnsafeMutableRawPointer?, UInt64, UInt32, UnsafePointer<UInt8>?, Int
) -> Void

private enum RustFrontendABIStatus: Int32 {
    case accepted = 0
    case invalidArgument = 1
    case unavailable = 2
    case wrongThread = 3
}

private struct RustFrontendBackendInvocation: Decodable {
    let authority: UUID?
    let request: RustFrontendBackendRequest
}

/// Swift composition gives Rust an integer handle after choosing the trusted host. C callers
/// cannot supply a connection factory, endpoint, credential store or signing requirement.
@MainActor
enum RustFrontendBackendABI {
    private static var nextHost: UInt64 = 0
    fileprivate static var hosts: [UInt64: RustFrontendBackendHost] = [:]

    static func register(_ host: RustFrontendBackendHost) -> UInt64 {
        precondition(nextHost != UInt64.max)
        nextHost += 1
        hosts[nextHost] = host
        return nextHost
    }
}

@_cdecl("gh_frontend_backend_v1_open")
func ghFrontendBackendOpen(
    _ host: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int, _ scope: UnsafeMutablePointer<UInt64>?
) -> Int32 {
    guard Thread.isMainThread else { return RustFrontendABIStatus.wrongThread.rawValue }
    guard let bytes, let scope, (1...BackendXPCCodec.maximumHelloBytes).contains(count),
          let kind = try? BackendXPCCodec.decode(BackendXPCScope.self, from: Data(bytes: bytes, count: count)) else {
        return RustFrontendABIStatus.invalidArgument.rawValue
    }
    return MainActor.assumeIsolated {
        guard let id = RustFrontendBackendABI.hosts[host]?.open(kind) else { return RustFrontendABIStatus.unavailable.rawValue }
        scope.pointee = id
        return RustFrontendABIStatus.accepted.rawValue
    }
}

@_cdecl("gh_frontend_backend_v1_submit")
func ghFrontendBackendSubmit(
    _ host: UInt64, _ scope: UInt64, _ id: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
    _ context: UnsafeMutableRawPointer?, _ callback: RustFrontendBackendCallback?
) -> Int32 {
    guard Thread.isMainThread else { return RustFrontendABIStatus.wrongThread.rawValue }
    guard let bytes, let callback, (1...BackendXPCCodec.maximumMessageBytes).contains(count),
          let command = try? BackendXPCCodec.decode(
              RustFrontendBackendInvocation.self, from: Data(bytes: bytes, count: count)
          ) else {
        return RustFrontendABIStatus.invalidArgument.rawValue
    }
    return MainActor.assumeIsolated {
        let writeID = command.request.command
        let admitted = RustFrontendBackendABI.hosts[host]?.submit(
            id: id, scope: scope, expectedAuthority: command.authority, request: command.request
        ) { event in
            publish(event, id: id, command: writeID, context: context, callback: callback)
        }
        return admitted == true ? RustFrontendABIStatus.accepted.rawValue : RustFrontendABIStatus.unavailable.rawValue
    }
}

@_cdecl("gh_frontend_backend_v1_cancel")
func ghFrontendBackendCancel(_ host: UInt64, _ id: UInt64) -> Int32 {
    withFrontendHost(host) { $0.cancel(id) }
}

@_cdecl("gh_frontend_backend_v1_close")
func ghFrontendBackendClose(_ host: UInt64, _ scope: UInt64) -> Int32 {
    withFrontendHost(host) { $0.close(scope) }
}

@_cdecl("gh_frontend_backend_v1_shutdown")
func ghFrontendBackendShutdown(_ host: UInt64) -> Int32 {
    withFrontendHost(host) {
        RustFrontendBackendABI.hosts.removeValue(forKey: host)
        $0.shutdown()
    }
}

private func withFrontendHost(_ host: UInt64, _ run: @MainActor (RustFrontendBackendHost) -> Void) -> Int32 {
    guard Thread.isMainThread else { return RustFrontendABIStatus.wrongThread.rawValue }
    return MainActor.assumeIsolated {
        guard let entry = RustFrontendBackendABI.hosts[host] else { return RustFrontendABIStatus.unavailable.rawValue }
        run(entry)
        return RustFrontendABIStatus.accepted.rawValue
    }
}

private func publish(
    _ event: RustFrontendBackendOperations.Event, id: UInt64, command: UUID?, context: UnsafeMutableRawPointer?,
    callback: RustFrontendBackendCallback
) {
    let kind: UInt32
    let bytes: Data
    do {
        switch event {
        case .prompt(let prompt):
            kind = 1
            bytes = try BackendXPCCodec.encode(prompt)
        case .success(let result):
            kind = 2
            bytes = try BackendXPCCodec.encode(
                result, limit: BackendXPCReadTransfer.maximumResultBytes + BackendXPCCodec.maximumHelloBytes
            )
        case .failure(let failure):
            kind = 3
            bytes = try BackendXPCCodec.encode(failure)
        }
    } catch {
        if case .prompt = event { return }
        let failure = RustFrontendBackendFailure.backend(command.map { .uncertain(command: $0) } ?? .responseTooLarge)
        let fallback = (try? BackendXPCCodec.encode(failure)) ?? Data(#"{"transport":{}}"#.utf8)
        fallback.withUnsafeBytes { callback(context, id, 3, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
        return
    }
    bytes.withUnsafeBytes { callback(context, id, kind, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
}
