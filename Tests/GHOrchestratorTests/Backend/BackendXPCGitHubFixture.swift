import Foundation
import GitHubCore
@testable import GHOrchestrator

/// Every fixture feature uses one GitHubClient and one HTTP recorder.
actor BackendXPCGitHubFixture: BackendXPCFeatureRuntime {
    private struct Patch {
        let reference: BackendXPCReference
        let revision: BackendXPCDiffRevision
        let page: Int
        let path: String
        let bytes: Data
    }

    private let client: GitHubClient
    private weak var state: BackendXPCState?
    private var references: [BackendXPCDashboardCategory: [UUID: DashboardRevisionReference]] = [:]
    private var selectedAction: (reference: UUID, wire: BackendXPCActionDetails, domain: ActionsCheckDetails)?
    private var patch: Patch?

    init(transport: BackendXPCHTTPFixture) {
        client = GitHubClient(
            transport: transport, credentialSource: PRViewerFixtureCredentials(),
            apiBaseURL: URL(string: "https://api.example.test")!, graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 1_791_590_400) }
        )
    }

    func bind(_ state: BackendXPCState) { self.state = state }

    func refresh(_ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration) async throws -> BackendXPCDashboardSnapshot {
        guard let state else { throw BackendXPCFailure.unavailable }
        let selection: DashboardListingRequest.Category = switch category {
        case .authored: .authored
        case .reviewRequested: .reviewRequested
        case .observed: .observedRepositories([])
        }
        let listing = try await client.loadDashboard(.init(category: selection, pageSize: 50))
        var mapped: [UUID: DashboardRevisionReference] = [:]
        var rows: [BackendXPCDashboardRow] = []
        for row in listing.rows {
            let address = wireAddress(row.revision.address)
            let reference: BackendXPCReference?
            if let head = row.revision.headOID {
                let value = try await state.reference(scope: .dashboard(category), address: address, head: head)
                guard value.generation == generation else { throw BackendXPCFailure.staleGeneration }
                mapped[value.id] = row.revision
                reference = value
            } else {
                reference = nil
            }
            rows.append(BackendXPCDashboardRow(
                address: address, title: row.title, author: row.authorLogin, url: row.url, isDraft: row.isDraft,
                createdAt: row.createdAt, updatedAt: row.updatedAt,
                review: BackendXPCDashboardRow.Review(rawValue: row.reviewStatus.rawValue) ?? .none,
                mergeability: BackendXPCDashboardRow.Mergeability(rawValue: row.mergeable.rawValue.lowercased()) ?? .unknown,
                checks: switchChecks(row.checkRollupState), reference: reference
            ))
        }
        try Task.checkCancellation()
        references[category] = mapped
        let warnings = listing.accessWarnings.map { warning in
            switch warning.scope {
            case .searchRow(let page, let index):
                BackendXPCDashboardWarning(page: page, index: index, address: nil, field: nil)
            case .field(let page, let index, let address, let field):
                BackendXPCDashboardWarning(page: page, index: index, address: address.map(wireAddress), field: field == .headOID ? .head : .checks)
            }
        }
        if !warnings.isEmpty { return .partial(rows, warnings: warnings) }
        return rows.isEmpty ? .empty : .ready(rows)
    }

    func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
        let pinned = try await client.authenticatedSessionClient()
        if case .repositories(let cursor) = operation {
            guard cursor == nil else { throw BackendXPCFailure.invalidMessage }
            let items = try await pinned.listRepositories().map {
                BackendXPCRepository(owner: $0.owner, name: $0.name, url: URL(string: "https://github.com/\($0.fullName)")!)
            }
            return .repositories(.init(items: items, next: nil))
        }
        guard let reference = operation.reference else { throw BackendXPCFailure.invalidMessage }
        let stamp = try resolve(reference)
        let address = stamp.address
        switch operation {
        case .summary:
            let summary = try await pinned.pullRequestSummary(address)
            guard let base = summary.baseRefOid, summary.headRefOid == reference.head else { throw BackendXPCFailure.staleReference }
            return .summary(.init(title: summary.title, body: summary.body, head: reference.head, base: base,
                                  isDraft: summary.isDraft, canComment: summary.locked != true))
        case .conversation(_, let cursor):
            let page = try await pinned.pullRequestActivity(address, after: cursor)
            return .conversation(.init(items: page.nodes.map {
                BackendXPCComment(id: $0.id, body: $0.body, author: $0.author?.login, createdAt: $0.createdAt)
            }, next: page.pageInfo.endCursor))
        case .checks(_, let cursor):
            let page = try await pinned.pullRequestChecks(address, after: cursor)
            guard page.headRefOid == reference.head else { throw BackendXPCFailure.staleReference }
            return .checks(.init(items: page.checks.nodes.map {
                let status: BackendXPCDashboardRow.Checks = switch $0.conclusion?.lowercased() {
                case "success": .successful
                case "failure": .failed
                default: .pending
                }
                return BackendXPCCheck(id: $0.id, name: $0.name, status: status, url: $0.url)
            }, next: page.checks.pageInfo.endCursor))
        case .files(_, let cursor):
            let catalog = try await pinned.pullRequestDiff(address, after: cursor)
            guard catalog.headRefOid == reference.head else { throw BackendXPCFailure.staleReference }
            let files = catalog.files.nodes.map {
                BackendXPCFile(path: $0.path, previousPath: nil, additions: $0.additions, deletions: $0.deletions, viewed: $0.isViewed)
            }
            return .files(.init(revision: wireRevision(catalog.revision), changedFiles: catalog.changedFiles,
                                files: .init(items: files, next: catalog.files.pageInfo.endCursor)))
        case .patch(_, let revision, let page, let path, let offset):
            let bytes = try await patchBytes(pinned, reference: reference, revision: revision, page: page, path: path)
            let (chunk, next) = try chunk(bytes, offset: offset, limit: BackendXPCPatchChunk.maximumBytes)
            return .patch(.init(path: path, content: chunk, nextOffset: next))
        case .actions(_, let target):
            let domainTarget: ActionsCheckTarget = switch target {
            case .run(let id): .run(id: id)
            case .job(let id, let run): .job(id: id, runID: run)
            }
            let details = try await pinned.loadActionsCheckDetails(for: stamp, target: domainTarget)
            let wire = BackendXPCActionDetails(
                runID: details.runID, attempt: details.runAttempt, status: details.runStatus, conclusion: details.runConclusion,
                runURL: details.runURL, jobID: details.jobID, jobAttempt: details.jobAttempt,
                jobStatus: details.jobStatus, jobConclusion: details.jobConclusion, jobURL: details.jobURL,
                canRerun: details.viewerCanRetry, retryLimitReached: details.retryLimitReached
            )
            selectedAction = (reference.id, wire, details)
            return .actions(wire)
        case .jobLog(_, let selection, let offset):
            guard let selectedAction, selectedAction.reference == reference.id, selectedAction.wire == selection else {
                throw BackendXPCFailure.staleReference
            }
            let log = try await pinned.loadActionsJobLog(for: selectedAction.domain)
            let (chunk, next) = try chunk(Data(log.text.utf8), offset: offset, limit: BackendXPCLogChunk.maximumBytes)
            return .jobLog(.init(content: chunk, nextOffset: next))
        case .confirmComment(_, let confirmation):
            let comments = try await pinned.recentPullRequestComments(address)
            return .confirmedComment(confirmation.match(in: comments).map(wireComment))
        case .repositories, .viewer, .dashboard, .settings, .actionsFeature:
            throw BackendXPCFailure.invalidMessage
        }
    }

    func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        let pinned = try await client.authenticatedSessionClient()
        guard let reference = operation.reference else { throw BackendXPCFailure.invalidMessage }
        let address = try resolve(reference).address
        switch operation {
        case .addComment(_, let body):
            let current = try await pinned.pullRequestDiffRevision(address)
            guard current.headRefOid == reference.head else { throw BackendXPCFailure.staleReference }
            try Task.checkCancellation()
            return .comment(wireComment(try await pinned.addPullRequestComment(pullRequestID: current.id, body: body)))
        case .setFileViewed(_, let revision, let path, let viewed):
            let current = try await pinned.pullRequestDiffRevision(address)
            guard current.headRefOid == reference.head, wireRevision(current) == revision else { throw BackendXPCFailure.staleReference }
            try await pinned.setPullRequestFileViewed(address, path: path, viewed: viewed, expected: current)
            return .fileViewed
        case .rerunFailedJob(_, let selection):
            guard let selectedAction, selectedAction.reference == reference.id, selectedAction.wire == selection else {
                throw BackendXPCFailure.staleReference
            }
            try await pinned.rerunFailedActionsJobs(for: selectedAction.domain)
            return .rerunAccepted
        case .viewer, .dashboard, .actionsFeature:
            throw BackendXPCFailure.unavailable
        }
    }

    private func patchBytes(
        _ client: GitHubClient, reference: BackendXPCReference, revision: BackendXPCDiffRevision, page: Int, path: String
    ) async throws -> Data {
        if let patch, patch.reference == reference, patch.revision == revision, patch.page == page, patch.path == path {
            return patch.bytes
        }
        let address = try resolve(reference).address
        let patches = try await client.pullRequestDiffPatches(address, page: page)
        let current = try await client.pullRequestDiffRevision(address)
        guard wireRevision(current) == revision, revision.head == reference.head else { throw BackendXPCFailure.staleReference }
        guard let patch = patches.first(where: { $0.filename == path })?.patch else { throw BackendXPCFailure.unavailable }
        let bytes = Data(patch.utf8)
        self.patch = Patch(reference: reference, revision: revision, page: page, path: path, bytes: bytes)
        return bytes
    }

    private func chunk(_ data: Data, offset: Int, limit: Int) throws -> (Data, Int?) {
        guard (0...data.count).contains(offset) else { throw BackendXPCFailure.invalidMessage }
        let end = offset + min(limit, data.count - offset)
        return (data.subdata(in: offset..<end), end == data.count ? nil : end)
    }

    private func resolve(_ reference: BackendXPCReference) throws -> DashboardRevisionReference {
        guard case .dashboard(let category) = reference.scope, let resolved = references[category]?[reference.id] else {
            throw BackendXPCFailure.staleReference
        }
        return resolved
    }

    private func wireAddress(_ address: PullRequestAddress) -> BackendXPCAddress {
        .init(owner: address.repository.owner, repository: address.repository.name, number: address.number)
    }

    private func wireRevision(_ value: PRDiffRevision) -> BackendXPCDiffRevision {
        .init(pullRequestID: value.id, base: value.baseRefOid, head: value.headRefOid)
    }

    private func wireComment(_ value: PRComment) -> BackendXPCComment {
        .init(id: value.id, body: value.body, author: value.author?.login, createdAt: value.createdAt)
    }

    private func switchChecks(_ value: CheckRollupState) -> BackendXPCDashboardRow.Checks {
        switch value {
        case .none: .missing
        case .unavailable: .withheld
        case .pending: .pending
        case .passing: .successful
        case .failing: .failed
        }
    }
}
