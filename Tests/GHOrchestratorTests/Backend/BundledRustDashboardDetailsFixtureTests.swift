#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustDashboardDetailsFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection
    private let required: Set<BackendXPCCapability> = [.rustDashboardActionsFixture, .rustDashboardDetailsFixture, .dashboard, .scopedState]
    private let address = BackendXPCAddress(owner: "elsewhere", repository: "library", number: 2)
    private let limits = BackendXPCDashboardQueryLimits(.init(
        searchResultLimit: 8, reviewThreadLimit: 8, reviewThreadCommentLimit: 4, checkContextLimit: 9
    ))
    private let restChecks = ["dashboardCheckRuns", "dashboardCommitStatuses"]
    private let confirm = "dashboardConfirmHead"
    private let review = "dashboardReviewComments"

    @Test(.timeLimit(.minutes(1)))
    func signedDashboardDetailsResolveTheListedOccurrenceWithoutRelisting() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        for rejected in [
            required.subtracting([.dashboard]),
            required.subtracting([.rustDashboardActionsFixture]),
            required.subtracting([.rustDashboardActionsFixture]).union([.rustViewerActionsFixture]),
            required.union([.rustViewerConversationFixture])
        ] {
            await #expect(throws: BackendXPCFailure.unavailable) {
                try await Connection.connect(identity, requiring: rejected, requesting: [])
            }
        }
        let first = try await Connection.connect(identity, requiring: required, requesting: [])
        #expect(first.peer.capabilities == required)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await first.install(account, endpoint: endpoint)

        let listing = BackendXPCRustDashboardListing(category: .reviewRequested, pageSize: 8, repositories: [])
        guard case .rustDashboard(.listing(let snapshot)) = try await first.client.send(
            .rustDashboard(.list(account: account, listing)), on: first.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        let row = try #require(snapshot.rows.first { $0.address == address })
        let reference = try #require(row.reference)
        #expect(row.checks == .failed)
        #expect(reference.head == String(repeating: "b", count: 40) && reference.scope == .dashboard(.reviewRequested))
        let listings = try await fetch(endpoint, "dashboard/trace")
        let baseline = try await audit(first, account: account)
        #expect(baseline == .init(entered: 1, attempts: 1, terminal: 1, swiftEntries: 0))
        #expect(try await trace(endpoint).isEmpty)

        let checks = BackendXPCDashboardRead.checks(reference, verdict: .failing, limits: limits)
        let comments = BackendXPCDashboardRead.reviewComments(reference, limits: limits)
        let forged = BackendXPCReference(
            incarnation: reference.incarnation, generation: reference.generation, scope: reference.scope,
            id: UUID(), address: reference.address, head: reference.head, base: nil
        )
        await #expect(throws: BackendXPCFailure.staleReference) {
            try await read(first, .reviewComments(forged, limits: limits))
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await read(first, .confirmRetry(reference, runID: 99, jobID: 50, command: UUID()))
        }
        #expect(try await trace(endpoint).isEmpty)

        try await control("external", endpoint)
        guard case .checks(let external) = try await read(first, checks) else { throw BackendXPCFailure.invalidMessage }
        #expect(external.workflowRuns.isEmpty)
        let link = ExternalCheckItem(name: "External CI", status: "failure",
                                     detailsURL: URL(string: "https://ci.example.test/build/2"), summary: "Fixture external status")
        #expect(external.externalChecks == [link])
        let firstChecks = try await trace(endpoint)
        expectChecks(firstChecks, followedBy: [confirm])
        #expect(firstChecks.map(\.method).sorted() == ["GET", "GET", "POST"])
        #expect(firstChecks.map(\.bytes).reduce(0, +) == 312)
        #expect(firstChecks.last?.requestSHA256 == "71d6b41cf81c126c044ddceb230ce18dc14ed02a945e80d6002376420d9dd028")

        try await control("comments", endpoint)
        guard case .reviewComments(let result) = try await read(first, comments) else { throw BackendXPCFailure.invalidMessage }
        #expect(result.threadCount == 1)
        let comment = try #require(result.comments.first)
        #expect(result.comments.count == 1)
        #expect(comment.url.absoluteString == "https://github.com/elsewhere/library/pull/2#fixture-comment")
        #expect(comment.authorLogin == "fixture-reviewer" && comment.bodyText == "Fixture comment")
        #expect(comment.filePath == "Sources/File.swift" && comment.createdAt == Date(timeIntervalSince1970: 1791590400))
        let firstComments = try await trace(endpoint).dropFirst(firstChecks.count)
        #expect(firstComments.map(\.operation) == [review] && firstComments.map(\.bytes) == [395])
        #expect(firstComments.first?.requestSHA256 == "0febb07ab633e9e46f3eef5c81f054fdb87aca74ea9f6962cbca5703adf350a3")

        try await control("enriched", endpoint)
        guard case .checks(let enriched) = try await read(first, checks) else { throw BackendXPCFailure.invalidMessage }
        #expect(enriched.externalChecks == [link])
        let run = try #require(enriched.workflowRuns.first)
        #expect(enriched.workflowRuns.count == 1 && run.id == 99 && run.name == "CI")
        #expect(run.status == "completed" && run.conclusion == "success")
        let job = try #require(run.jobs.first)
        #expect(run.jobs.count == 1 && job.id == 50 && job.name == "Build")
        #expect(job.createdAt == Date(timeIntervalSince1970: 1791590400))
        let step = try #require(job.steps.first)
        #expect(job.steps.count == 1 && step.number == 2 && step.name == "Compile")
        #expect(step.detailsURL?.absoluteString == "https://github.com/elsewhere/library/actions/runs/99/job/50#step:2:1")
        let enrichment = try await trace(endpoint).dropFirst(firstChecks.count + firstComments.count)
        expectChecks(enrichment, followedBy: ["dashboardWorkflowRuns", "listWorkflowRunJobs", confirm])

        // 100 runs at 14 KB and 30 jobs with 100 steps are both above the 256 KiB bound of ordinary reads.
        try await fetch(endpoint, "large-reads/oversized", status: 204)
        await #expect(throws: BackendXPCFailure.responseTooLarge) { try await read(first, checks) }
        try await fetch(endpoint, "large-reads/large", status: 204)
        let largeStart = try await trace(endpoint).count
        guard case .checks(let large) = try await read(first, checks) else { throw BackendXPCFailure.invalidMessage }
        #expect(large.workflowRuns.first { $0.id == 99 }?.jobs.map(\.steps.count) == Array(repeating: 100, count: 30))
        let largeCalls = try await trace(endpoint).dropFirst(largeStart)
        #expect(largeCalls.filter { $0.bytes > 256 * 1024 }.map(\.operation) == ["dashboardWorkflowRuns", "listWorkflowRunJobs"])
        try await fetch(endpoint, "large-reads/normal", status: 204)
        let largeCount = try await trace(endpoint).count - firstChecks.count - firstComments.count - enrichment.count

        let failures: [(String, BackendXPCDashboardRead, BackendXPCDashboardFailure, [String], Int)] = [
            ("external-changed-head", checks, .detail(.changedHead), restChecks + [confirm], 200),
            ("comments-changed-head", comments, .detail(.changedHead), [review], 200),
            ("comments-denied", comments, .requestStatus(403), [review], 403),
            ("enriched-denied-jobs", checks, .workflowJobs(runID: 99, status: 403),
             restChecks + ["dashboardWorkflowRuns", "listWorkflowRunJobs"], 403)
        ]
        for (mode, operation, failure, operations, status) in failures {
            let count = try await trace(endpoint).count
            try await control(mode, endpoint)
            await #expect(throws: BackendXPCFailure.dashboard(failure)) { try await read(first, operation) }
            let calls = try await trace(endpoint).dropFirst(count)
            if operations.first == restChecks[0] {
                expectChecks(calls, followedBy: Array(operations.dropFirst(2)))
            } else {
                #expect(calls.map(\.operation) == operations)
            }
            #expect(calls.last?.status == status)
        }
        let beforeCancellation = try await trace(endpoint).count
        #expect(beforeCancellation == 18 + largeCount)

        try await control("hold-comments", endpoint)
        let request = UUID()
        let cancelled = Task { try await read(first, comments, request: request) }
        try await control("arrived", endpoint)
        #expect(try await first.client.send(.cancel(request), on: first.peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.cancelled) { try await cancelled.value }
        try await control("release", endpoint)

        try await control("hold-comments", endpoint)
        let crossing = Task { try await read(first, comments) }
        try await control("arrived", endpoint)
        let replacement = try await Connection.connect(identity, requiring: required, requesting: [])
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        let replacementAccount = UUID()
        try await replacement.install(replacementAccount, endpoint: endpoint)
        await #expect(throws: (any Error).self) { try await crossing.value }
        try await control("release", endpoint)
        await #expect(throws: BackendXPCFailure.staleGeneration) { try await read(replacement, comments) }

        let final = try await trace(endpoint)
        #expect(final.dropFirst(beforeCancellation).map(\.operation) == [review, review])
        #expect(try await fetch(endpoint, "dashboard/trace") == listings)
        #expect(try await fetch(endpoint, "actions-fixture/trace") == Data("[]".utf8))
        #expect(try await fetch(endpoint, "actions-log-fixture/trace") == Data("[]".utf8))
        let audit = try await audit(replacement, account: replacementAccount)
        #expect(audit == .init(entered: 13, attempts: 21 + UInt64(largeCount), terminal: 13, swiftEntries: 0))
        print("RUST_DASHBOARD_DETAILS_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func read(
        _ connection: Connection, _ operation: BackendXPCDashboardRead, request: UUID = UUID()
    ) async throws -> BackendXPCDashboardReadResult {
        let expected = operation.reference.generation
        guard case .read(.dashboard(let result), let generation) = try await connection.client.send(
            .read(.dashboard(operation), generation: expected), id: request, on: connection.peer
        ), generation == expected else { throw BackendXPCFailure.invalidMessage }
        return result
    }

    private func audit(_ connection: Connection, account: UUID) async throws -> BackendXPCRustFixtureAudit {
        guard case .rustDashboard(.audit(let audit)) = try await connection.client.send(
            .rustDashboard(.audit(account: account)), on: connection.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        return audit
    }

    private struct Call: Decodable {
        let operation: String
        let method: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
    }

    private func expectChecks(_ calls: some Collection<Call>, followedBy tail: [String]) {
        #expect(calls.prefix(2).map(\.operation).sorted() == restChecks.sorted())
        #expect(calls.dropFirst(2).map(\.operation) == tail)
    }

    @discardableResult
    private func fetch(_ endpoint: URL, _ path: String, status: Int = 200) async throws -> Data {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == status)
        return data
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        try await JSONDecoder().decode([Call].self, from: fetch(endpoint, "dashboard-details-fixture/trace"))
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        try await fetch(endpoint, "dashboard-details-fixture/\(action)", status: 204)
    }
}
#endif
