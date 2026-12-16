#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

enum RustBackendDashboardDetailsCodec {
    enum Reply { case checks, comments }

    static func encode(
        _ read: BackendXPCDashboardRead, generation: BackendXPCGeneration
    ) throws -> (UInt32, Data, Reply) {
        var bytes = try RustBackendDashboardCodec.encode(.resolve(read.reference), generation: generation).bytes
        let code: Int
        let reply: Reply
        switch read {
        case .checks(_, let verdict, let limits):
            code = GH_BRIDGE_DASHBOARD_DETAILS_CHECKS
            let value: UInt8 = switch verdict {
            case .none: 0
            case .unavailable: 1
            case .pending: 2
            case .passing: 3
            case .failing: 4
            }
            bytes.append(contentsOf: [value, UInt8(limits.domain.checkContextLimit)])
            reply = .checks
        case .reviewComments(_, let limits):
            code = GH_BRIDGE_DASHBOARD_DETAILS_COMMENTS
            bytes.append(contentsOf: [UInt8(limits.domain.reviewThreadLimit), UInt8(limits.domain.reviewThreadCommentLimit)])
            reply = .comments
        case .confirmRetry:
            throw BackendXPCFailure.unavailable
        }
        guard bytes.count <= GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        return (UInt32(code), bytes, reply)
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCDashboardReadResult {
        var input = RustBackendSettingsCodec.Input(bytes)
        let result: BackendXPCDashboardReadResult
        switch reply {
        case .checks:
            let runs = try rows(&input, minimum: 18, read: run)
            let checks = try rows(&input, minimum: 8, read: check)
            let isComplete: Bool? = input.remaining == 0 ? nil : try input.flag()
            result = .checks(DashboardCheckDetails(workflowRuns: runs, externalChecks: checks, isComplete: isComplete))
        case .comments:
            let threads = try input.integer(UInt32.self)
            let comments = try rows(&input, minimum: 10, read: comment)
            result = .reviewComments(DashboardReviewComments(threadCount: Int(threads), comments: comments))
        }
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        return result
    }

    static func failure(_ reason: UInt64, bytes: Data) -> BackendXPCFailure {
        var input = RustBackendSettingsCodec.Input(bytes)
        switch reason {
        case 0 where bytes.isEmpty: return .dashboard(.detail(.changedHead))
        case 1 where bytes.isEmpty: return .dashboard(.detail(.missingHead))
        case 2 where bytes.isEmpty: return .dashboard(.detail(.changedSession))
        case 3:
            guard let status = try? input.integer(UInt16.self), (300...599).contains(status),
                  input.remaining == 0 else { return .invalidMessage }
            return .dashboard(.requestStatus(Int(status)))
        case 4:
            guard let run = try? input.integer(Int64.self), run > 0,
                  let status = try? input.integer(UInt16.self), status == 0 || (300...599).contains(status),
                  input.remaining == 0 else { return .invalidMessage }
            return .dashboard(.workflowJobs(runID: Int(run), status: status == 0 ? nil : Int(status)))
        default: return .invalidMessage
        }
    }

#if !RUST_ONLY_BACKEND
    static func loopbackURL(target: String, post: Bool, port: UInt16) -> URL? {
        let head = String(repeating: "b", count: 40)
        let repo = "/repos/elsewhere/library"
        guard !post else { return nil } // The existing fixture handles the GraphQL endpoint.
        switch target {
        case "\(repo)/commits/\(head)/check-runs?per_page=9",
             "\(repo)/commits/\(head)/status?per_page=9",
             "\(repo)/actions/runs?head_sha=\(head)&per_page=100",
             "\(repo)/actions/runs/99/jobs":
            return URL(string: "http://127.0.0.1:\(port)\(target)")
        default: return nil
        }
    }

    static func probeLoopbackURL(target: String, post: Bool, port: UInt16) -> URL? {
        guard !post else { return nil }
        let head = String(repeating: "a", count: 40)
        let repo = "/repos/fixture/project"
        switch target {
        case "\(repo)/commits/\(head)/check-runs?per_page=15",
             "\(repo)/commits/\(head)/status?per_page=15",
             "\(repo)/actions/runs?head_sha=\(head)&per_page=100",
             "\(repo)/actions/runs/10/jobs", "\(repo)/actions/runs/10/jobs?page=2", "\(repo)/actions/runs/20/jobs":
            return URL(string: "http://127.0.0.1:\(port)\(target)")
        default:
            return nil
        }
    }
#endif

    private struct URLParts: Encodable {
        let scheme: String?
        let host: String?
        let port: Int?
        let hasUserInfo: Bool
        let path: String
        let encodedPath: String
    }

    static func urlParts(_ value: String) -> String? {
        guard let url = URLComponents(string: value),
              let bytes = try? JSONEncoder().encode(URLParts(
                scheme: url.scheme, host: url.host, port: url.port, hasUserInfo: url.user != nil || url.password != nil,
                path: url.path, encodedPath: url.percentEncodedPath
              ))
        else { return nil }
        return String(decoding: bytes, as: UTF8.self)
    }

    private typealias Input = RustBackendSettingsCodec.Input

    private static func rows<T>(_ input: inout Input, minimum: Int, read: (inout Input) throws -> T) throws -> [T] {
        let count = try input.integer(UInt32.self)
        return try input.rows(Int(count), minimum: minimum, decode: read)
    }

    private static func optionalText(_ input: inout Input) throws -> String? {
        try input.flag() ? input.text() : nil
    }

    private static func optionalDate(_ input: inout Input) throws -> Date? {
        try input.flag() ? input.date() : nil
    }

    private static func run(_ input: inout Input) throws -> WorkflowRunItem {
        let id = try input.integer(Int64.self)
        let name = try input.text()
        let status = try input.text()
        let conclusion = try optionalText(&input)
        let url = try input.optionalURL()
        let jobs = try rows(&input, minimum: 21, read: job)
        return WorkflowRunItem(id: Int(id), name: name, status: status, conclusion: conclusion, detailsURL: url, jobs: jobs)
    }

    private static func job(_ input: inout Input) throws -> ActionJobItem {
        let id = try input.integer(Int64.self)
        let name = try input.text()
        let status = try input.text()
        let conclusion = try optionalText(&input)
        let created = try optionalDate(&input)
        let started = try optionalDate(&input)
        let completed = try optionalDate(&input)
        let url = try input.optionalURL()
        let steps = try rows(&input, minimum: 16, read: step)
        return ActionJobItem(id: Int(id), name: name, status: status, conclusion: conclusion, createdAt: created,
                             startedAt: started, completedAt: completed, detailsURL: url, steps: steps)
    }

    private static func step(_ input: inout Input) throws -> ActionStepItem {
        let number = try input.integer(Int64.self)
        let name = try input.text()
        let status = try input.text()
        let conclusion = try optionalText(&input)
        let started = try optionalDate(&input)
        let completed = try optionalDate(&input)
        let url = try input.optionalURL()
        return ActionStepItem(number: Int(number), name: name, status: status, conclusion: conclusion,
                              startedAt: started, completedAt: completed, detailsURL: url)
    }

    private static func check(_ input: inout Input) throws -> ExternalCheckItem {
        let name = try input.text()
        let status = try input.text()
        let conclusion = try optionalText(&input)
        let url = try input.optionalURL()
        let summary = try optionalText(&input)
        let target: ActionsCheckTarget?
        if try input.flag() {
            let job = Int(try input.integer(Int64.self))
            let run = try input.flag() ? Int(input.integer(Int64.self)) : nil
            target = .job(id: job, runID: run)
        } else {
            target = nil
        }
        return ExternalCheckItem(name: name, status: status, conclusion: conclusion, detailsURL: url,
                                 summary: summary, actionsTarget: target)
    }

    private static func comment(_ input: inout Input) throws -> UnresolvedReviewCommentSnapshot {
        guard let url = URL(string: try input.text()) else { throw BackendXPCFailure.invalidMessage }
        let author = try input.text()
        let body = try input.text()
        let path = try input.text()
        let avatar = try input.optionalURL()
        let created = try optionalDate(&input)
        return UnresolvedReviewCommentSnapshot(url: url, authorLogin: author, bodyText: body, filePath: path,
                                               authorAvatarURL: avatar, createdAt: created)
    }
}
#endif
