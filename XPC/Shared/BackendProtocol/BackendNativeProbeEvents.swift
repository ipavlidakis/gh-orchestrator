#if BACKEND_NATIVE_PROBE
import Darwin
import Foundation
import Synchronization

enum BackendNativeProbeEvents {
    private struct Output {
        let descriptor: Int32
        let mode: String
        let endpoint: URL
        var action: String?
        var window: String?
        var dashboard: BackendXPCCursor?
    }

    private static let output = Mutex<Output?>(nil)

    static var fixtureEndpoint: URL? { output.withLock { $0?.endpoint } }
    static var presentedDashboard: BackendXPCCursor? { output.withLock { $0?.dashboard } }
    static var isMeasuringFirstPatch: Bool { output.withLock { $0?.action == "firstPatchProfile" } }

    static func dashboardApplied(_ checkpoint: BackendXPCCursor, rows: Int) {
        output.withLock { $0?.dashboard = checkpoint }
        emit("dashboardApplied", fields: [
            "incarnation": checkpoint.incarnation.uuidString, "revision": checkpoint.revision, "rows": rows
        ])
    }

    static func open(_ file: URL, mode: String, endpoint: URL) throws {
        let descriptor = Darwin.open(file.path, O_WRONLY | O_APPEND | O_NOFOLLOW | O_CLOEXEC)
        var metadata = stat()
        guard descriptor >= 0 else { throw CocoaError(.fileWriteNoPermission) }
        guard fstat(descriptor, &metadata) == 0, metadata.st_uid == getuid(),
              metadata.st_mode & S_IFMT == S_IFREG, metadata.st_mode & 0o077 == 0, metadata.st_nlink == 1 else {
            Darwin.close(descriptor)
            throw CocoaError(.fileWriteNoPermission)
        }
        output.withLock { $0 = Output(descriptor: descriptor, mode: mode, endpoint: endpoint) }
    }

    static func emit(_ event: String, scenario: String? = nil, fields: [String: any Sendable] = [:]) {
        output.withLock { output in
            guard var sink = output else { return }
            if event == "actionStart" { sink.action = scenario }
            if event == "windowBegin" { sink.window = scenario }
            var value = fields
            value["event"] = event
            value["mode"] = sink.mode
            value["appPID"] = getpid()
            value["monotonicNs"] = DispatchTime.now().uptimeNanoseconds
            value["scenario"] = scenario ?? sink.action ?? sink.window
            guard var data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return }
            data.append(0x0a)
            let written = data.withUnsafeBytes { bytes in Darwin.write(sink.descriptor, bytes.baseAddress, bytes.count) }
            if written != data.count { Darwin.exit(EX_IOERR) }
            if event == "complete" || event == "error" { sink.action = nil }
            if event == "windowEnd" { sink.window = nil }
            output = sink
        }
    }

    static func ipc(_ direction: String, _ operation: String, _ bytes: Int) {
        emit("ipc", fields: ["direction": direction, "operation": operation, "bytes": bytes])
    }
}
#endif
