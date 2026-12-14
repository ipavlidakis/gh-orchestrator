import Foundation

enum BackendXPCFailure: Error, Codable, Equatable, Sendable {
    case incompatibleVersion
    case disconnected
    case invalidMessage
    case unavailable
    case signedOut
    case denied
    case missingHead
    case expiredReference
    case staleReference
    case staleGeneration
    case cancelled
    case throttled(BackendXPCThrottle)
    case responseTooLarge
    case capacityExceeded
    case alreadySubmitted
    case uncertain(command: UUID)
}

struct BackendXPCPage<Item: Codable & Equatable & Sendable>: Codable, Equatable, Sendable {
    let items: [Item]
    let next: String?
}

struct BackendXPCRepository: Codable, Equatable, Sendable {
    let owner: String
    let name: String
    let url: URL
}

struct BackendXPCPullRequestSummary: Codable, Equatable, Sendable {
    let title: String
    let body: String
    let head: String
    let base: String
    let isDraft: Bool
    let canComment: Bool
}

struct BackendXPCComment: Codable, Equatable, Sendable {
    let id: String
    let body: String
    let author: String?
    let createdAt: Date
}

struct BackendXPCCheck: Codable, Equatable, Sendable {
    let id: String
    let name: String
    let status: BackendXPCDashboardRow.Checks
    let url: URL?
}

struct BackendXPCFile: Codable, Equatable, Sendable {
    let path: String
    let previousPath: String?
    let additions: Int
    let deletions: Int
    let viewed: Bool
}

struct BackendXPCDiffRevision: Codable, Equatable, Sendable {
    let pullRequestID: String
    let base: String
    let head: String
}

struct BackendXPCFilePage: Codable, Equatable, Sendable {
    let revision: BackendXPCDiffRevision
    let changedFiles: Int
    let files: BackendXPCPage<BackendXPCFile>
}

struct BackendXPCPatchChunk: Codable, Equatable, Sendable {
    let path: String
    let content: Data
    let nextOffset: Int?

    static let maximumBytes = 64 * 1024
}

enum BackendXPCActionTarget: Codable, Equatable, Sendable {
    case run(Int)
    case job(Int, expectedRun: Int?)
}

struct BackendXPCActionDetails: Codable, Equatable, Sendable {
    let runID: Int
    let attempt: Int
    let status: String
    let conclusion: String?
    let runURL: URL?
    let jobID: Int?
    let jobAttempt: Int?
    let jobStatus: String?
    let jobConclusion: String?
    let jobURL: URL?
    let canRerun: Bool
    let retryLimitReached: Bool
}

struct BackendXPCLogChunk: Codable, Equatable, Sendable {
    let content: Data
    let nextOffset: Int?

    static let maximumBytes = 64 * 1024
}

enum BackendXPCRead: Codable, Equatable, Sendable {
    case summary(BackendXPCReference)
    case conversation(BackendXPCReference, after: String?)
    case checks(BackendXPCReference, after: String?)
    case files(BackendXPCReference, after: String?)
    case patch(BackendXPCReference, revision: BackendXPCDiffRevision, page: Int, path: String, offset: Int)
    case actions(BackendXPCReference, target: BackendXPCActionTarget)
    case jobLog(BackendXPCReference, job: BackendXPCActionDetails, offset: Int)
    case repositories(after: String?)
    case confirmComment(BackendXPCReference, confirmation: PRCommentConfirmation)

    var reference: BackendXPCReference? {
        switch self {
        case .repositories: nil
        case .summary(let reference), .conversation(let reference, _), .checks(let reference, _),
             .files(let reference, _), .patch(let reference, _, _, _, _), .actions(let reference, _),
             .jobLog(let reference, _, _), .confirmComment(let reference, _): reference
        }
    }

    func accepts(_ value: BackendXPCReadResult) -> Bool {
        switch (self, value) {
        case (.summary(let reference), .summary(let value)):
            value.head == reference.head && reference.base.map { $0 == value.base } != false
        case (.files(let reference, _), .files(let value)):
            value.revision.head == reference.head && reference.base.map { $0 == value.revision.base } != false
        case (.conversation, .conversation), (.checks, .checks), (.actions, .actions),
             (.repositories, .repositories), (.confirmComment, .confirmedComment): true
        case (.patch(_, _, _, let path, let offset), .patch(let chunk)):
            chunk.path == path && chunk.content.count <= BackendXPCPatchChunk.maximumBytes &&
                isValidChunk(chunk.content, offset: offset, next: chunk.nextOffset)
        case (.jobLog(_, _, let offset), .jobLog(let chunk)):
            chunk.content.count <= BackendXPCLogChunk.maximumBytes &&
                isValidChunk(chunk.content, offset: offset, next: chunk.nextOffset)
        default: false
        }
    }

    private func isValidChunk(_ content: Data, offset: Int, next: Int?) -> Bool {
        guard offset >= 0 else { return false }
        guard let next else { return true }
        let (expected, overflow) = offset.addingReportingOverflow(content.count)
        return !overflow && !content.isEmpty && expected == next
    }
}

enum BackendXPCReadResult: Codable, Equatable, Sendable {
    case summary(BackendXPCPullRequestSummary)
    case conversation(BackendXPCPage<BackendXPCComment>)
    case checks(BackendXPCPage<BackendXPCCheck>)
    case files(BackendXPCFilePage)
    case patch(BackendXPCPatchChunk)
    case actions(BackendXPCActionDetails)
    case jobLog(BackendXPCLogChunk)
    case repositories(BackendXPCPage<BackendXPCRepository>)
    case confirmedComment(BackendXPCComment?)
}

enum BackendXPCWrite: Codable, Equatable, Sendable {
    case addComment(BackendXPCReference, body: String)
    case setFileViewed(BackendXPCReference, revision: BackendXPCDiffRevision, path: String, viewed: Bool)
    case rerunFailedJob(BackendXPCReference, job: BackendXPCActionDetails)

    var reference: BackendXPCReference {
        switch self {
        case .addComment(let reference, _), .setFileViewed(let reference, _, _, _), .rerunFailedJob(let reference, _): reference
        }
    }

    var invalidation: BackendXPCScope {
        switch self {
        case .addComment, .setFileViewed: .pullRequest(reference.address)
        case .rerunFailedJob: .actions(reference.address)
        }
    }

    func accepts(_ value: BackendXPCWriteResult) -> Bool {
        switch (self, value) {
        case (.addComment, .comment), (.setFileViewed, .fileViewed), (.rerunFailedJob, .rerunAccepted): true
        default: false
        }
    }
}

enum BackendXPCWriteResult: Codable, Equatable, Sendable {
    case comment(BackendXPCComment)
    case fileViewed
    case rerunAccepted
}
