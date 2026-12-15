import Foundation
import GitHubCore

struct DashboardParityOutput: Encodable {
    let version = 1
    let scenario: String
    let step: String
    let result: Result
    let elapsedMs: Double
    let calls: [DashboardParityTransport.Call]

    var httpRequestCount: Int { calls.count }
    var decodedResponseBytes: Int { calls.reduce(0) { $0 + $1.decodedResponseBytes } }

    func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(version, forKey: .version)
        try container.encode(scenario, forKey: .scenario)
        try container.encode(step, forKey: .step)
        try container.encode(result, forKey: .result)
        try container.encode(elapsedMs, forKey: .elapsedMs)
        try container.encode(calls, forKey: .calls)
        try container.encode(httpRequestCount, forKey: .httpRequestCount)
        try container.encode(decodedResponseBytes, forKey: .decodedResponseBytes)
        if scenario == "observed-100-cold-warm" {
            try container.encode(calls.compactMap(\.wire), forKey: .wireDigests)
        }
    }

    private enum CodingKeys: String, CodingKey {
        case version, scenario, step, result, elapsedMs, calls, httpRequestCount, decodedResponseBytes, wireDigests
    }

    enum Result: Encodable, Sendable {
        case listing(DashboardListing)
        case comments(DashboardReviewComments)
        case checks(DashboardCheckDetails)
        case error(Failure)

        func encode(to encoder: any Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            switch self {
            case .listing(let listing):
                try container.encode("listing", forKey: .kind)
                try container.encode(listing.rows.map(Row.init), forKey: .rows)
                try container.encode(listing.accessWarnings.map(Warning.init), forKey: .warnings)
            case .comments(let details):
                try container.encode("comments", forKey: .kind)
                try container.encode(details.threadCount, forKey: .threadCount)
                try container.encode(details.comments.map(Comment.init), forKey: .comments)
            case .checks(let details):
                try container.encode("checks", forKey: .kind)
                try container.encode(details.workflowRuns.count, forKey: .workflowRunCount)
                try container.encode(details.externalChecks, forKey: .externalChecks)
            case .error(let error):
                try container.encode("error", forKey: .kind)
                try container.encode(error, forKey: .error)
            }
        }

        private enum CodingKeys: String, CodingKey {
            case kind, rows, warnings, threadCount, comments, workflowRunCount, externalChecks, error
        }
    }

    struct Failure: Encodable, Sendable {
        let code: String
        var message: String?
        var messages: [String]?
        var status: Int?
        var rateKind: String?
        var resource: String?
        var retryAt: Int?

        init?(_ error: any Error) {
            switch error {
            case is CancellationError: self.init(code: "cancelled")
            case DashboardDetailError.changedHead: self.init(code: "changedHead")
            case DashboardDetailError.missingHead: self.init(code: "missingHead")
            case DashboardDetailError.changedSession: self.init(code: "changedSession")
            case PullRequestSnapshotServiceError.invalidResponse(let message):
                self.init(code: "invalidResponse", message: message)
            case PullRequestSnapshotServiceError.requestFailed(let message, nil):
                guard message.contains("1,000-result search limit") else { return nil }
                self.init(code: "searchCap", message: message)
            case PullRequestSnapshotServiceError.requestFailed(_, .some(let underlying)):
                self.init(underlying)
            case GitHubAPIClientError.requestFailed(let status, let message):
                self.init(code: "httpFailure", message: message, status: status)
            case GitHubAPIClientError.graphQLRequestFailed(let messages):
                self.init(code: "graphQLFailure", messages: messages)
            case GitHubAPIClientError.rateLimited(let rate):
                self.init(
                    code: "rateLimited", message: rate.message, status: rate.statusCode,
                    rateKind: rate.kind.rawValue, resource: rate.resource, retryAt: Int(rate.retryAt.timeIntervalSince1970)
                )
            default: return nil
            }
        }

        private init(
            code: String, message: String? = nil, messages: [String]? = nil, status: Int? = nil,
            rateKind: String? = nil, resource: String? = nil, retryAt: Int? = nil
        ) {
            self.code = code
            self.message = message
            self.messages = messages
            self.status = status
            self.rateKind = rateKind
            self.resource = resource
            self.retryAt = retryAt
        }
    }

    private struct Row: Encodable {
        let address: String
        let head: String?
        let title: String
        let url: URL
        let author: String?
        let isDraft: Bool
        let createdAt: Int?
        let updatedAt: Int
        let review: ReviewStatus
        let mergeable: MergeableState
        let verdict: CheckRollupState

        init(_ row: DashboardListing.Row) {
            address = row.id
            head = row.revision.headOID
            title = row.title
            url = row.url
            author = row.authorLogin
            isDraft = row.isDraft
            createdAt = row.createdAt.map { Int($0.timeIntervalSince1970) }
            updatedAt = Int(row.updatedAt.timeIntervalSince1970)
            review = row.reviewStatus
            mergeable = row.mergeable
            verdict = row.checkRollupState
        }
    }

    private struct Warning: Encodable {
        let page: Int
        let index: Int
        let field: String?
        let address: String?
        let message: String

        init(_ warning: DashboardAccessWarning) {
            message = warning.message
            switch warning.scope {
            case .searchRow(let page, let index):
                self.page = page
                self.index = index
                field = nil
                address = nil
            case .field(let page, let index, let address, let field):
                self.page = page
                self.index = index
                self.field = field == .headOID ? "headOID" : "checkVerdict"
                self.address = address.map { "\($0.repository.normalizedLookupKey)#\($0.number)" }
            }
        }
    }

    private struct Comment: Encodable {
        let url: URL
        let author: String
        let body: String
        let file: String
        let avatarURL: URL?
        let createdAt: Int?

        init(_ value: UnresolvedReviewCommentSnapshot) {
            url = value.url
            author = value.authorLogin
            body = value.bodyText
            file = value.filePath
            avatarURL = value.authorAvatarURL
            createdAt = value.createdAt.map { Int($0.timeIntervalSince1970) }
        }
    }
}
