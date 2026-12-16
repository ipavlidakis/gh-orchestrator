#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Copies the bridge's verified read values into the existing Actions presentation.
enum RustBackendActionsCodec {
    static func encode(
        _ reference: BackendXPCReference, target: ActionsCheckTarget, generation: BackendXPCGeneration, viewer: Bool
    ) throws -> (code: UInt32, bytes: Data) {
        var bytes = try viewer
            ? viewerReference(reference, generation: generation)
            : RustBackendDashboardCodec.encode(.resolve(reference), generation: generation).bytes
        let code: Int
        switch target {
        case .run(let id):
            code = GH_BRIDGE_ACTIONS_RUN
            append(id, to: &bytes)
        case .job(let id, let runID):
            code = runID == nil ? GH_BRIDGE_ACTIONS_JOB : GH_BRIDGE_ACTIONS_JOB_WITH_RUN
            append(id, to: &bytes)
            if let runID { append(runID, to: &bytes) }
        }
        guard bytes.count <= GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        return (UInt32(code), bytes)
    }

    private static func viewerReference(_ reference: BackendXPCReference, generation: BackendXPCGeneration) throws -> Data {
        guard reference.scope == .pullRequest(reference.address) else { throw BackendXPCFailure.expiredReference }
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(reference.incarnation, to: &bytes)
        RustBackendDashboardCodec.append(reference.generation.account, to: &bytes)
        RustBackendDashboardCodec.append(reference.generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(reference.generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(reference.id, to: &bytes)
        try RustBackendDashboardCodec.append(reference.address.owner, to: &bytes)
        try RustBackendDashboardCodec.append(reference.address.repository, to: &bytes)
        append(reference.address.number, to: &bytes)
        try RustBackendDashboardCodec.append(reference.head, to: &bytes)
        bytes.append(reference.base == nil ? 0 : 1)
        if let base = reference.base { try RustBackendDashboardCodec.append(base, to: &bytes) }
        return bytes
    }

    static func decode(
        _ bytes: Data, reference: BackendXPCReference, selection: BackendXPCActionsSelection? = nil
    ) throws -> BackendXPCActionsReadResult {
        var input = RustBackendSettingsCodec.Input(bytes)
        let viewerCanRetry = try input.flag()
        let retryLimitReached = try input.flag()
        let runID = try input.integer(Int64.self)
        let runAttempt = try input.integer(Int64.self)
        let runStatus = try input.text()
        let runConclusion = try optionalText(&input)
        let runURL = try input.optionalURL()
        var jobID: Int?
        var jobAttempt: Int?
        var jobStatus: String?
        var jobConclusion: String?
        var jobURL: URL?
        if try input.flag() {
            jobID = Int(try input.integer(Int64.self))
            jobAttempt = try input.flag() ? Int(input.integer(Int64.self)) : nil
            jobStatus = try input.text()
            jobConclusion = try optionalText(&input)
            jobURL = try input.optionalURL()
        }
        let jobSummary: ActionsCheckDetails.JobSummary?
        if jobID != nil, input.remaining > 0 {
            jobSummary = try .init(
                name: optionalText(&input), startedAt: input.flag() ? input.date() : nil,
                completedAt: input.flag() ? input.date() : nil, failedStep: optionalText(&input)
            )
        } else {
            jobSummary = nil
        }
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        let presentation = ActionsCheckDetails.Presentation(
            runID: Int(runID), runAttempt: Int(runAttempt), runStatus: runStatus, runConclusion: runConclusion, runURL: runURL,
            jobID: jobID, jobAttempt: jobAttempt, jobStatus: jobStatus, jobConclusion: jobConclusion, jobURL: jobURL,
            viewerCanRetry: viewerCanRetry, retryLimitReached: retryLimitReached, jobSummary: jobSummary
        )
        return .details(selection ?? .init(id: UUID(), address: reference.address), presentation)
    }

#if !RUST_ONLY_BACKEND
    static func loopbackURL(target: String, post: Bool, port: UInt16) -> URL? {
        if post {
            guard target == "/graphql" else { return nil }
        } else {
            let prefix = "/repos/fixture/project/actions/"
            guard target.hasPrefix(prefix) else { return nil }
            let parts = target.dropFirst(prefix.count).split(separator: "/", omittingEmptySubsequences: false)
            guard parts.count == 2, parts[0] == "jobs" || parts[0] == "runs",
                  let id = Int64(parts[1]), id > 0, String(id) == parts[1] else { return nil }
        }
        return URL(string: "http://127.0.0.1:\(port)\(target)")
    }
#endif

    private static func optionalText(_ input: inout RustBackendSettingsCodec.Input) throws -> String? {
        try input.flag() ? input.text() : nil
    }

    private static func append(_ value: Int, to bytes: inout Data) {
        withUnsafeBytes(of: Int64(value).bigEndian) { bytes.append(contentsOf: $0) }
    }
}
#endif
