#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GitHubCore
import Testing
@testable import GHOrchestrator

struct BundledRustViewerActionsFixtureTests {
    private typealias Connection = BundledRustViewerFilesFixtureTests.Connection
    private let required: Set<BackendXPCCapability> = [.rustViewerActionsFixture, .dashboard, .lifecycle, .scopedState, .pullRequests, .actions]
    private let job = "/repos/fixture/project/actions/jobs/50"
    private let run = "/repos/fixture/project/actions/runs/99"
    private let checksFirst = "11b07f294b3767099d2dd552edcf7e24282e75e87e3c608d8bbcda71c56768b3"
    private let checksNext = "96c821cdc7c483dabf00454b61a78a3b1771006ba017e0b616b46ca064a29857"
    private let access = "ccd74b7c1d3abac9147e9da8e5b04281055cc4f5744d25eb0c28fe73ce6346ec"

    @Test(.timeLimit(.minutes(1)))
    func signedViewerChecksAreTheActionsAuthorityForTheOriginalPeer() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await Connection.connect(identity, requiring: required.union([.rustViewerFilesFixture]))
        }
        let first = try await Connection.connect(identity, requiring: required)
        let pid = first.channel.physicalConnection.processIdentifier
        try #require(pid > 0 && pid != ProcessInfo.processInfo.processIdentifier)
        #expect(first.peer.capabilities == required)
        let account = UUID()
        await #expect(throws: BackendXPCFailure.signedOut) { try await first.audit(account) }
        try await first.install(account, endpoint: endpoint)

        let subscription = try await first.configureAndSubscribe(refresh: false)
        let dashboard = try await first.reference(subscription)
        #expect(dashboard.address == .init(owner: "fixture", repository: "project", number: 1))
        let listings = try await trace(endpoint, at: "dashboard/trace")
        let beforeBind = try await first.audit(account)
        #expect(listings.count == 2 && beforeBind.attempts == 2)
        try await first.bind(dashboard, subscription: subscription.id)
        await #expect(throws: BackendXPCFailure.unavailable) { try await first.read(.summary, reference: dashboard) }
        await #expect(throws: BackendXPCFailure.unavailable) { try await first.read(.files(after: nil), reference: dashboard) }
        let afterBind = try await first.audit(account)
        #expect(afterBind.attempts == beforeBind.attempts)
        #expect(try await trace(endpoint, at: "viewer-actions-fixture/trace").isEmpty)
        #expect(try await trace(endpoint, at: "actions-fixture/trace").isEmpty)

        let page = try await checks(first, dashboard)
        let reference = try #require(page.actionsReference)
        #expect(reference.incarnation == first.peer.incarnation)
        #expect(reference.generation == dashboard.generation && reference.address == dashboard.address)
        #expect(reference.scope == .pullRequest(reference.address) && reference.base == nil)
        #expect(page.headRefOid == String(repeating: "A", count: 40) && reference.head == page.headRefOid?.lowercased())
        #expect(page.checks.nodes.map(\.name) == ["build", "external/scan", "policy"])
        let nextCursor = try page.checks.pageInfo.nextCursor()
        let cursor = try #require(nextCursor)
        #expect(cursor == "checks-next")
        let checksTrace = try await trace(endpoint, at: "viewer-actions-fixture/trace")
        #expect(checksTrace.map(\.requestSHA256) == [checksFirst])
        #expect(try await trace(endpoint, at: "actions-fixture/trace").isEmpty)
        let repository = try #require(dashboard.address.viewerAddress?.repository)
        let target = try #require(page.checks.nodes.first?.actionsTarget(in: repository))
        #expect(target == .job(id: 50, runID: 99))

        let original = try await details(first, target, reference)
        #expect(original.selection.address == reference.address)
        #expect(original.presentation == .init(
            runID: 99, runAttempt: 3, runStatus: "completed", runConclusion: "failure",
            runURL: URL(string: "https://github.com/fixture/project/actions/runs/99"),
            jobID: 50, jobAttempt: 2, jobStatus: "completed", jobConclusion: "failure",
            jobURL: URL(string: "https://github.com/fixture/project/actions/runs/99/job/50"),
            viewerCanRetry: false, retryLimitReached: true
        ))
        try await control("write", endpoint)
        let current = try await details(first, .run(id: 99), reference)
        #expect(current.presentation.runAttempt == 4 && current.presentation.jobID == nil)
        #expect(current.presentation.viewerCanRetry)
        let positive = try await trace(endpoint, at: "actions-fixture/trace")
        #expect(positive.map(\.target) == [job, run, "/graphql", run, "/graphql"])
        #expect(positive.map(\.method) == ["GET", "GET", "POST", "GET", "POST"])
        #expect(positive.map(\.requestSHA256).filter { $0 == access }.count == 2)

        for forged in [
            dashboard,
            changed(reference, id: UUID()),
            changed(reference, head: String(repeating: "b", count: 40)),
            changed(reference, base: String(repeating: "a", count: 40))
        ] {
            await #expect(throws: BackendXPCFailure.expiredReference) { try await details(first, .run(id: 99), forged) }
        }
        await #expect(throws: BackendXPCFailure.unavailable) {
            try await first.client.send(.read(.actionsFeature(.jobLog(original.selection)), generation: reference.generation), on: first.peer)
        }
        #expect(try await trace(endpoint, at: "actions-fixture/trace") == positive)

        try await control("hold", endpoint)
        let held = Task { try await details(first, .run(id: 99), reference) }
        try await control("arrived", endpoint)
        await #expect(throws: BackendXPCFailure.dashboard(.detail(.changedHead))) {
            try await checks(first, dashboard, after: cursor)
        }
        try await control("release", endpoint)
        await #expect(throws: BackendXPCFailure.expiredReference) { try await held.value }
        await #expect(throws: BackendXPCFailure.expiredReference) { try await details(first, .run(id: 99), reference) }
        let changedHead = try await trace(endpoint, at: "actions-fixture/trace")
        #expect(changedHead.count == positive.count + 1 && changedHead.last?.target == run)

        let reissued = try #require(try await checks(first, dashboard).actionsReference)
        #expect(reissued.id != reference.id && reissued.head == reference.head)
        try await first.unbind()
        await #expect(throws: BackendXPCFailure.expiredReference) { try await details(first, .run(id: 99), reissued) }
        try await first.bind(dashboard, subscription: subscription.id)
        let oldPeer = try #require(try await checks(first, dashboard).actionsReference)
        #expect(oldPeer.id != reissued.id)

        try await control("hold", endpoint)
        let crossing = Task { try await details(first, .run(id: 99), oldPeer) }
        try await control("arrived", endpoint)
        let replacement = try await Connection.connect(identity, requiring: required)
        #expect(replacement.peer.incarnation == first.peer.incarnation)
        await #expect(throws: BackendXPCFailure.signedOut) { try await details(replacement, .run(id: 99), oldPeer) }
        try await replacement.install(account, endpoint: endpoint)
        await #expect(throws: (any Error).self) { try await crossing.value }
        try await control("release", endpoint)
        let afterRetirement = try await trace(endpoint, at: "actions-fixture/trace")
        #expect(afterRetirement.count == changedHead.count + 1 && afterRetirement.last?.target == run)

        let restored = try await replacement.subscribe(.dashboard(.observed))
        let restoredReference = try await replacement.reference(restored)
        #expect(restoredReference == dashboard)
        try await replacement.bind(restoredReference, subscription: restored.id)
        let replacementPage = try await checks(replacement, restoredReference)
        let newPeer = try #require(replacementPage.actionsReference)
        #expect(newPeer.id != oldPeer.id && newPeer.head == oldPeer.head && newPeer.generation == oldPeer.generation)
        await #expect(throws: BackendXPCFailure.expiredReference) { try await details(replacement, .run(id: 99), oldPeer) }
        #expect(try await trace(endpoint, at: "actions-fixture/trace") == afterRetirement)
        #expect(try await details(replacement, .run(id: 99), newPeer).presentation.viewerCanRetry)

        let finalChecks = try await trace(endpoint, at: "viewer-actions-fixture/trace")
        #expect(finalChecks.map(\.requestSHA256) == [checksFirst, checksNext, checksFirst, checksFirst, checksFirst])
        let finalActions = try await trace(endpoint, at: "actions-fixture/trace")
        #expect(finalActions.map(\.target) == positive.map(\.target) + [run, run, run, "/graphql"])
        #expect(try await trace(endpoint, at: "dashboard/trace") == listings)
        #expect(try await trace(endpoint, at: "viewer/trace").isEmpty)
        let audit = try await replacement.audit(account)
        #expect(audit == .init(entered: 19, attempts: 16, terminal: 19, swiftEntries: 0))
        print("RUST_VIEWER_ACTIONS_SIGNED appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) audit=\(audit)")
        await first.client.shutdown()
        await replacement.client.shutdown()
    }

    private func changed(_ ref: BackendXPCReference, id: UUID? = nil, head: String? = nil, base: String? = nil) -> BackendXPCReference {
        .init(incarnation: ref.incarnation, generation: ref.generation, scope: ref.scope, id: id ?? ref.id,
              address: ref.address, head: head ?? ref.head, base: base)
    }

    private func checks(_ connection: Connection, _ reference: BackendXPCReference, after: String? = nil) async throws -> BackendXPCViewerCheckPage {
        guard case .checks(let page) = try await connection.read(.checks(after: after), reference: reference)
        else { throw BackendXPCFailure.invalidMessage }
        return page
    }

    private func details(
        _ connection: Connection, _ target: ActionsCheckTarget, _ reference: BackendXPCReference
    ) async throws -> (selection: BackendXPCActionsSelection, presentation: ActionsCheckDetails.Presentation) {
        guard case .read(.actionsFeature(.details(let selection, let presentation)), _) = try await connection.client.send(
            .read(.actionsFeature(.details(.viewer(reference), target: target)), generation: reference.generation), on: connection.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        return (selection, presentation)
    }

    private struct Call: Decodable, Equatable {
        let method: String
        let target: String
        let status: Int
        let bytes: Int
        let requestSHA256: String
    }

    private func control(_ action: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-fixture/\(action)"))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private func trace(_ endpoint: URL, at path: String) async throws -> [Call] {
        let (data, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == 200)
        return try JSONDecoder().decode([Call].self, from: data)
    }
}
#endif
