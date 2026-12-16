#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustActionsLogFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection

    @Test(.timeLimit(.minutes(1)))
    func signedOriginalJobLogUsesTwoBoundedIsolatedEffects() async throws {
        let environment = ProcessInfo.processInfo.environment
        let endpoint = try #require(environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let origin = try #require(environment["GH_RUST_ACTIONS_LOG_ORIGIN"])
        try #require(["dashboard", "viewer"].contains(origin))
        let viewer = origin == "viewer"
        let identity = try #require(XPCPeerIdentity())
        let fixture: BackendXPCCapability = viewer ? .rustViewerActionsFixture : .rustDashboardActionsFixture
        let capability: BackendXPCCapability = .rustActionsLogPreviewFixture
        let required: Set<BackendXPCCapability> = [.actions, .scopedState, fixture, capability]
        let integrated = environment["GH_RUST_ACTIONS_LOG_INTEGRATED"] == "1"
        let capabilities = integrated ? BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
            : viewer ? required.union([.dashboard, .lifecycle, .pullRequests]) : required
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, requiring: [.actions, capability])
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, requiring: required.subtracting([.actions]), requesting: [])
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, requiring: required.union([
                viewer ? .rustDashboardActionsFixture : .rustViewerActionsFixture
            ]))
        }
        let first = try await Connection.connect(identity, requiring: capabilities, requesting: [])
        #expect(first.peer.capabilities == capabilities)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        let account = UUID()
        try await first.install(account, endpoint: endpoint)

        let dashboard: BackendXPCReference
        let reference: BackendXPCReference
        var checksCursor: String?
        if viewer {
            let subscription = try await first.configureAndSubscribe(refresh: false)
            dashboard = try await first.reference(subscription)
            try await first.bind(dashboard, subscription: subscription.id)
            #expect(try await trace(endpoint).isEmpty)
            let page = try await checks(first, dashboard)
            reference = try #require(page.actionsReference)
            checksCursor = try page.checks.pageInfo.nextCursor()
        } else if integrated {
            let subscription = try await first.configureAndSubscribe(refresh: false, authored: true)
            dashboard = try await first.reference(subscription)
            reference = dashboard
        } else {
            let listing = BackendXPCRustDashboardListing(category: .authored, pageSize: 2, repositories: [])
            guard case .rustDashboard(.listing(let snapshot)) = try await first.client.send(
                .rustDashboard(.list(account: account, listing)), on: first.peer
            ) else { throw BackendXPCFailure.invalidMessage }
            let address = BackendXPCAddress(owner: "fixture", repository: "project", number: 1)
            dashboard = try #require(snapshot.rows.first { $0.address == address }?.reference)
            reference = dashboard
        }

        let source: BackendXPCActionsOrigin = viewer ? .viewer(reference) : .dashboard(reference)
        let original = try await details(first, source, .job(id: 50, runID: 99))
        #expect(original.presentation.jobAttempt == 2 && original.presentation.runAttempt == 3)
        try await fetch(endpoint, "actions-fixture/write", status: 204)
        let advanced = try await details(first, source, .run(id: 99))
        #expect(advanced.presentation.runAttempt == 4 && advanced.presentation.jobID == nil)
        let listings = try await fetch(endpoint, "dashboard/trace")
        let metadata = try await fetch(endpoint, "actions-fixture/trace")
        let baseline = try await audit(first, account: account, viewer: viewer)
        #expect(try await trace(endpoint).isEmpty)

        let fabricated = BackendXPCActionsSelection(id: UUID(), address: reference.address)
        let wrongAddress = BackendXPCActionsSelection(
            id: original.selection.id, address: .init(owner: "fixture", repository: "project", number: 2)
        )
        for selection in [advanced.selection, fabricated, wrongAddress] {
            await #expect(throws: BackendXPCFailure.expiredReference) {
                try await open(first, selection, reference.generation)
            }
        }
        #expect(try await trace(endpoint).isEmpty)

        let plain = try await open(first, original.selection, reference.generation)
        #expect(plain == .init(text: "first line\nlast line\n", truncation: nil))
        let afterOpen = try await trace(endpoint)
        #expect(afterOpen.map(\.leg) == ["api", "storage"])
        #expect(afterOpen.map(\.anonymous) == [false, true])
        #expect(afterOpen.map(\.originalJob) == [true, false])
        #expect(afterOpen.map(\.status) == [302, 200])
        #expect(afterOpen.first?.bytes == 70 * 1024)

        try await logMode("large", endpoint)
        let large = try await open(first, original.selection, reference.generation)
        #expect(large.truncation == .beginning && large.text.utf8.count == 64 * 1024)
        #expect(large.text.hasPrefix("first\n") && !large.text.contains("END"))
        try await logMode("lines", endpoint)
        let lines = try await open(first, original.selection, reference.generation)
        #expect(lines.truncation == .end && lines.text.split(separator: "\n").count == 400)
        #expect(lines.text.hasPrefix("line 006\n") && lines.text.hasSuffix("line 405"))

        let failures: [(String, ActionsCheckError, [String], [Int])] = [
            ("denied", .logAccessDenied, ["api"], [403]),
            ("expired", .logExpired, ["api", "storage"], [302, 410]),
            ("invalid", .logUnavailable, ["api", "storage"], [302, 200]),
            ("reject", .logRedirectRejected, ["api"], [302]),
            ("redirect", .logRedirectRejected, ["api", "storage"], [302, 302])
        ]
        for (mode, failure, legs, statuses) in failures {
            let count = try await trace(endpoint).count
            try await logMode(mode, endpoint)
            await #expect(throws: BackendXPCFailure.actions(.diagnostics(failure))) {
                try await open(first, original.selection, reference.generation)
            }
            let calls = try await trace(endpoint).dropFirst(count)
            #expect(calls.map(\.leg) == legs && calls.map(\.status) == statuses)
        }
        let completed = try await trace(endpoint)
        #expect(completed.count == 14)
        #expect(completed.allSatisfy { $0.valid && $0.cookieFree && $0.method == "GET" })
        #expect(completed.allSatisfy { $0.leg == "api" ? $0.originalJob && !$0.anonymous : $0.anonymous })
        let afterFailures = try await audit(first, account: account, viewer: viewer)
        #expect(afterFailures.attempts == baseline.attempts + UInt64(completed.count))
        #expect(afterFailures.swiftEntries == 0)

        try await logMode("hold-storage", endpoint)
        let request = UUID()
        let cancelled = Task { try await open(first, original.selection, reference.generation, request: request) }
        try await logMode("arrived", endpoint)
        _ = try await first.client.send(.cancel(request), on: first.peer)
        await #expect(throws: BackendXPCFailure.cancelled) { try await cancelled.value }
        try await logMode("release", endpoint)
        let afterCancel = try await trace(endpoint)
        #expect(afterCancel.dropFirst(completed.count).map(\.leg) == ["api", "storage"])

        if viewer {
            try await logMode("hold-api", endpoint)
            let held = Task { try await open(first, original.selection, reference.generation) }
            try await logMode("arrived", endpoint)
            let cursor = try #require(checksCursor)
            await #expect(throws: BackendXPCFailure.dashboard(.detail(.changedHead))) {
                try await checks(first, dashboard, after: cursor)
            }
            try await logMode("release", endpoint)
            await #expect(throws: BackendXPCFailure.expiredReference) { try await held.value }
            await #expect(throws: BackendXPCFailure.expiredReference) {
                try await open(first, original.selection, reference.generation)
            }
            #expect(try await trace(endpoint).dropFirst(afterCancel.count).map(\.leg) == ["api"])
            let issued = try #require(try await checks(first, dashboard).actionsReference)
            let selected = try await details(first, .viewer(issued), .job(id: 50, runID: 99))
            try await replacePeer(
                first, for: selected.selection, reference: issued, dashboard: dashboard, endpoint: endpoint,
                identity: identity, capabilities: capabilities, account: account, viewer: true
            )
        } else {
            try await replacePeer(
                first, for: original.selection, reference: reference, dashboard: dashboard, endpoint: endpoint,
                identity: identity, capabilities: capabilities, account: account, viewer: false
            )
            #expect(try await fetch(endpoint, "actions-fixture/trace") == metadata)
        }
        #expect(try await fetch(endpoint, "dashboard/trace") == listings)
        #expect(try await fetch(endpoint, "viewer/trace") == Data("[]".utf8))
        print("RUST_ACTIONS_LOG_SIGNED origin=\(origin) appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid)")
        await first.client.shutdown()
    }

    private func replacePeer(
        _ first: Connection, for selection: BackendXPCActionsSelection, reference: BackendXPCReference,
        dashboard: BackendXPCReference, endpoint: URL, identity: XPCPeerIdentity,
        capabilities: Set<BackendXPCCapability>, account: UUID, viewer: Bool
    ) async throws {
        let before = try await trace(endpoint).count
        try await logMode("hold-api", endpoint)
        let held = Task { try await open(first, selection, reference.generation) }
        try await logMode("arrived", endpoint)
        let replacement = try await Connection.connect(identity, requiring: capabilities, requesting: [])
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        try await replacement.install(account, endpoint: endpoint)
        await #expect(throws: (any Error).self) { try await held.value }
        try await logMode("release", endpoint)
        if viewer {
            let subscription = try await replacement.subscribe(.dashboard(.observed))
            try await replacement.bind(dashboard, subscription: subscription.id)
        }
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await open(replacement, selection, reference.generation)
        }
        let after = try await trace(endpoint).dropFirst(before)
        #expect(after.map(\.leg) == ["api"])
        #expect(after.first?.valid == true)
        #expect(try await audit(replacement, account: account, viewer: viewer).swiftEntries == 0)
        await replacement.client.shutdown()
    }

    private func checks(_ connection: Connection, _ reference: BackendXPCReference, after: String? = nil) async throws -> BackendXPCViewerCheckPage {
        guard case .checks(let page) = try await connection.read(.checks(after: after), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        return page
    }

    private func details(
        _ connection: Connection, _ origin: BackendXPCActionsOrigin, _ target: ActionsCheckTarget
    ) async throws -> (selection: BackendXPCActionsSelection, presentation: ActionsCheckDetails.Presentation) {
        guard case .read(.actionsFeature(.details(let selection, let presentation)), _) = try await connection.client.send(
            .read(.actionsFeature(.details(origin, target: target)), generation: origin.reference.generation), on: connection.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        return (selection, presentation)
    }

    private func open(
        _ connection: Connection, _ selection: BackendXPCActionsSelection, _ generation: BackendXPCGeneration, request: UUID = UUID()
    ) async throws -> ActionsJobLog {
        guard case .read(.actionsFeature(.jobLog(let log)), let returnedGeneration) = try await connection.client.send(
            .read(.actionsFeature(.jobLog(selection)), generation: generation), id: request, on: connection.peer
        ), returnedGeneration == generation else { throw BackendXPCFailure.invalidMessage }
        return log
    }

    private func audit(_ connection: Connection, account: UUID, viewer: Bool) async throws -> BackendXPCRustFixtureAudit {
        if viewer { return try await connection.audit(account) }
        guard case .rustDashboard(.audit(let audit)) = try await connection.client.send(
            .rustDashboard(.audit(account: account)), on: connection.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        return audit
    }

    private struct Call: Decodable {
        let leg: String
        let method: String
        let status: Int
        let bytes: Int
        let valid: Bool
        let anonymous: Bool
        let cookieFree: Bool
        let originalJob: Bool
    }

    @discardableResult
    private func fetch(_ endpoint: URL, _ path: String, status: Int = 200) async throws -> Data {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == status)
        return data
    }

    private func trace(_ endpoint: URL) async throws -> [Call] {
        try await JSONDecoder().decode([Call].self, from: fetch(endpoint, "actions-log-fixture/trace"))
    }

    private func logMode(_ action: String, _ endpoint: URL) async throws {
        try await fetch(endpoint, "actions-log-fixture/\(action)", status: 204)
    }
}
#endif
