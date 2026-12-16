#if BACKEND_NATIVE_PROBE
import Darwin
import Foundation
import Synchronization

enum BackendNativeProbeEvents {
    private struct DashboardResume {
        let feed: ObjectIdentifier
        let peer: BackendXPCPeer
        let checkpoint: BackendXPCCursor
        var consumerReady = false
    }

    private struct Output {
        let descriptor: Int32
        let mode: String
        let endpoint: URL
        let rustRuntime: Bool
        var action: String?
        var window: String?
        var dashboard: BackendXPCCursor?
        var reconnectOpen = false
        var dashboardResume: DashboardResume?
    }

    private static let output = Mutex<Output?>(nil)

    static var fixtureEndpoint: URL? { output.withLock { $0?.endpoint } }
    static var usesRustRuntime: Bool { output.withLock { $0?.rustRuntime == true } }
    static var presentedDashboard: BackendXPCCursor? { output.withLock { $0?.dashboard } }
    static var isMeasuringFirstPatch: Bool { output.withLock { $0?.action == "firstPatchProfile" } }

    static func dashboardApplied(_ checkpoint: BackendXPCCursor, rows: Int) {
        output.withLock { $0?.dashboard = checkpoint }
        emit("dashboardApplied", fields: [
            "incarnation": checkpoint.incarnation.uuidString, "revision": checkpoint.revision, "rows": rows
        ])
    }

    static func open(_ file: URL, mode: String, endpoint: URL, rustRuntime: Bool = false) throws {
        let descriptor = Darwin.open(file.path, O_WRONLY | O_APPEND | O_NOFOLLOW | O_CLOEXEC)
        var metadata = stat()
        guard descriptor >= 0 else { throw CocoaError(.fileWriteNoPermission) }
        guard fstat(descriptor, &metadata) == 0, metadata.st_uid == getuid(),
              metadata.st_mode & S_IFMT == S_IFREG, metadata.st_mode & 0o077 == 0, metadata.st_nlink == 1 else {
            Darwin.close(descriptor)
            throw CocoaError(.fileWriteNoPermission)
        }
        output.withLock { $0 = Output(descriptor: descriptor, mode: mode, endpoint: endpoint, rustRuntime: rustRuntime) }
    }

    static func emit(_ event: String, scenario: String? = nil, fields: [String: any Sendable] = [:]) {
        output.withLock { output in
            guard var sink = output else { return }
            if event == "actionStart" {
                sink.action = scenario
                sink.reconnectOpen = scenario == "disconnect"
                sink.dashboardResume = nil
            }
            if event == "windowBegin" { sink.window = scenario }
            write(event, scenario: scenario ?? sink.action ?? sink.window, fields: fields, to: sink)
            if event == "complete" || event == "error" { sink.action = nil }
            if event == "windowEnd" { sink.window = nil }
            output = sink
        }
    }

    static func ipc(_ direction: String, _ operation: String, _ bytes: Int) {
        emit("ipc", fields: ["direction": direction, "operation": operation, "bytes": bytes])
    }

    static func reconnect(_ event: String, fields: [String: any Sendable] = [:]) {
        output.withLock { output in
            guard let sink = output, sink.reconnectOpen else { return }
            write(event, scenario: "disconnect", fields: fields, to: sink)
        }
    }

    static func finishReconnect(rows: Int) {
        output.withLock { output in
            guard var sink = output, sink.reconnectOpen else { return }
            write("reconnectEvidenceComplete", scenario: "disconnect", fields: ["rows": rows], to: sink)
            sink.reconnectOpen = false
            sink.dashboardResume = nil
            output = sink
        }
    }

    static func dashboardResubscribed(feed: ObjectIdentifier, peer: BackendXPCPeer, checkpoint: BackendXPCCursor) {
        let resume = DashboardResume(feed: feed, peer: peer, checkpoint: checkpoint)
        output.withLock { output in
            guard var sink = output, sink.reconnectOpen, sink.dashboard == checkpoint else { return }
            write("reconnectDashboardSubscribed", scenario: "disconnect", fields: dashboardResumeFields(resume), to: sink)
            sink.dashboardResume = resume
            output = sink
        }
    }

    static func dashboardConsumerReady(feed: ObjectIdentifier) {
        output.withLock { output in
            guard var sink = output, sink.reconnectOpen, var resume = sink.dashboardResume,
                  resume.feed == feed, resume.checkpoint == sink.dashboard, !resume.consumerReady else { return }
            write("reconnectDashboardConsumerReady", scenario: "disconnect", fields: dashboardResumeFields(resume), to: sink)
            resume.consumerReady = true
            sink.dashboardResume = resume
            output = sink
        }
    }

    static func hasResumedDashboard(on peer: BackendXPCPeer, at checkpoint: BackendXPCCursor) -> Bool {
        output.withLock {
            guard let resume = $0?.dashboardResume, resume.consumerReady else { return false }
            return resume.peer == peer && resume.checkpoint == checkpoint
        }
    }

    private static func dashboardResumeFields(_ resume: DashboardResume) -> [String: any Sendable] {
        [
            "connectionID": resume.peer.connectionID.uuidString, "incarnation": resume.checkpoint.incarnation.uuidString,
            "revision": resume.checkpoint.revision
        ]
    }

    private static func write(_ event: String, scenario: String?, fields: [String: any Sendable], to sink: Output) {
        var value = fields
        value["event"] = event
        value["mode"] = sink.mode
        value["appPID"] = getpid()
        value["monotonicNs"] = DispatchTime.now().uptimeNanoseconds
        value["scenario"] = scenario
        guard var data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return }
        data.append(0x0a)
        let written = data.withUnsafeBytes { bytes in Darwin.write(sink.descriptor, bytes.baseAddress, bytes.count) }
        if written != data.count { Darwin.exit(EX_IOERR) }
    }
}
#endif
