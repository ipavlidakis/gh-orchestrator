import Foundation
import struct GHOrchestratorCore.AppSettings
import os
import XCTest
@testable import GHOrchestrator

private actor ConfigurationGate: BackendXPCFeatureRuntime {
    private var preparations: [UUID: CheckedContinuation<Void, Never>] = [:]
    private(set) var retryReplied = false

    func read(_: BackendXPCRead, generation _: BackendXPCGeneration) async throws -> BackendXPCReadResult {
        throw BackendXPCFailure.unavailable
    }

    func write(_: BackendXPCWrite, generation _: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        throw BackendXPCFailure.unavailable
    }

    func refresh(_: BackendXPCDashboardCategory, generation _: BackendXPCGeneration) async throws -> BackendXPCDashboardSnapshot {
        .empty
    }

    func configureNotifications(_: BackendXPCConfigurationChange, generation: BackendXPCGeneration) async {
        await withCheckedContinuation { preparations[generation.account] = $0 }
    }

    func waitForPreparation(_ account: UUID) async throws {
        let deadline = ContinuousClock.now + .seconds(2)
        while preparations[account] == nil {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    func release(_ account: UUID) { preparations.removeValue(forKey: account)?.resume() }
    func releaseAll() {
        let pending = preparations
        preparations.removeAll()
        for preparation in pending.values { preparation.resume() }
    }

    func recordRetryReply() { retryReplied = true }
}

@MainActor
final class BackendXPCProtocolTests: XCTestCase {
    func testSignedMachFixtureUsesOneRuntimeAndKeepsLargeResourcesLazy() async throws {
        let fixture = try await Fixture.signed()
        defer { fixture.listener?.invalidate() }
        let generation = await fixture.state.generation
        let dashboard = BackendXPCSubscriptionClient(client: fixture.client, scope: .dashboard(.authored))
        try await assertAsyncEqual(.changed(notifications: [])) { try await dashboard.synchronize() }
        await assertAsyncEqual(.dashboard(.loading(lastGood: []))) { await dashboard.snapshot }
        await assertAsyncEqual([]) { await fixture.http.routes }

        try await assertAsyncEqual(.acknowledged) { try await fixture.client.send(.refresh(.authored, generation: generation)) }
        _ = try await dashboard.synchronize()
        guard case .dashboard(.ready(let rows)) = await dashboard.snapshot else { return XCTFail("Expected the fixture listing") }
        XCTAssertEqual(rows.count, 100)
        let row = try XCTUnwrap(rows.first { $0.address.number == 1 })
        let reference = try XCTUnwrap(row.reference)
        await assertAsyncEqual([.listing, .listing]) { await fixture.http.routes }
        await assertAsyncEqual(49_863) { await fixture.http.listingBytes }

        let initialPeer = try await fixture.client.ready()
        await fixture.client.disconnect()
        try await assertAsyncEqual(.kept) { try await dashboard.synchronize() }
        let reconnectedPeer = try await fixture.client.ready()
        XCTAssertEqual(initialPeer.incarnation, reconnectedPeer.incarnation)
        XCTAssertNotEqual(initialPeer.connectionID, reconnectedPeer.connectionID)
        await assertAsyncEqual([.listing, .listing]) { await fixture.http.routes }
        await assertAsyncEqual(49_863) { await fixture.http.listingBytes }

        let discussion = try await fixture.client.send(.read(.conversation(reference, after: nil), generation: generation))
        guard case .read(.conversation(let conversation), _) = discussion else { return XCTFail("Expected conversation") }
        XCTAssertEqual(conversation.items.map(\.body), ["Fixture comment"])
        let catalog = try await fixture.client.send(.read(.files(reference, after: nil), generation: generation))
        guard case .read(.files(let files), _) = catalog else { return XCTFail("Expected file catalog") }
        XCTAssertEqual(files.changedFiles, 2100)
        XCTAssertEqual(files.files.items.map(\.path), [BackendXPCHTTPFixture.path])
        await assertAsyncEqual([.listing, .listing, .conversation, .files]) { await fixture.http.routes }

        var patch = Data()
        var offset: Int? = 0
        for _ in 0..<8 {
            guard let start = offset else { break }
            let result = try await fixture.client.send(.read(.patch(
                reference, revision: files.revision, page: 21, path: BackendXPCHTTPFixture.path, offset: start
            ), generation: generation))
            guard case .read(.patch(let chunk), _) = result else { return XCTFail("Expected selected patch chunk") }
            XCTAssertLessThanOrEqual(chunk.content.count, BackendXPCPatchChunk.maximumBytes)
            patch.append(chunk.content)
            offset = chunk.nextOffset
        }
        XCTAssertNil(offset)
        XCTAssertEqual(String(decoding: patch, as: UTF8.self), BackendXPCHTTPFixture.patch)
        XCTAssertTrue(String(decoding: patch, as: UTF8.self).contains(" line 5500 of the selected fixture file"))
        await assertAsyncEqual([.listing, .listing, .conversation, .files, .patch(21), .revision]) { await fixture.http.routes }

        let actions = try await fixture.client.send(.read(.actions(reference, target: .job(50, expectedRun: 99)), generation: generation))
        guard case .read(.actions(let detail), _) = actions else { return XCTFail("Expected Actions details") }
        XCTAssertEqual(detail.attempt, 3)
        let affected = BackendXPCSubscriptionClient(client: fixture.client, scope: .actions(reference.address))
        let unrelated = BackendXPCSubscriptionClient(client: fixture.client, scope: .pullRequest(reference.address))
        _ = try await affected.synchronize()
        _ = try await unrelated.synchronize()
        let command = UUID()
        let rerun = BackendXPCOperation.write(.rerunFailedJob(reference, job: detail), generation: generation)
        try await assertAsyncEqual(.written(.rerunAccepted, generation: generation)) { try await fixture.client.send(rerun, id: command) }
        await expectFailure(.alreadySubmitted) { try await fixture.client.send(rerun, id: command) }
        try await assertAsyncEqual(.changed(notifications: [])) { try await affected.synchronize() }
        try await assertAsyncEqual(.kept) { try await unrelated.synchronize() }
        await assertAsyncEqual(1) { await fixture.http.routes.filter { $0 == .rerun }.count }
        let repositories = try await fixture.client.send(.read(.repositories(after: nil), generation: generation))
        guard case .read(.repositories(let page), _) = repositories else { return XCTFail("Expected repository page") }
        XCTAssertEqual(page.items.map(\.name), ["project"])

        _ = try await fixture.client.send(.read(.conversation(reference, after: nil), generation: generation))
        await assertAsyncEqual(1) { await fixture.http.routes.filter { $0 == .patch(21) }.count }
        await dashboard.close()
        await fixture.client.shutdown()
        await expectFailure(.disconnected) { try await fixture.client.ready() }
    }

    func testAtomicSubscriptionsReplayOverflowAndGenerationReset() async throws {
        let fixture = try await Fixture.signed(historyLimit: 2)
        defer { fixture.listener?.invalidate() }
        let fast = BackendXPCSubscriptionClient(client: fixture.client, scope: .notifications)
        let slow = BackendXPCSubscriptionClient(client: fixture.client, scope: .notifications)
        let progress = BackendXPCSubscriptionClient(client: fixture.client, scope: .status)
        _ = try await fast.synchronize()
        _ = try await slow.synchronize()
        _ = try await progress.synchronize()
        let generation = await fixture.state.generation
        let event = notification(1)
        let waiting = Task { try await fast.synchronize(wait: true) }
        try await fixture.state.publish(event, generation: generation)
        try await assertAsyncEqual(.changed(notifications: [event])) { try await waiting.value }
        try await assertAsyncEqual(.kept) { try await fast.synchronize() }
        try await assertAsyncEqual(.changed(notifications: [event])) { try await slow.synchronize() }
        let throttle = BackendXPCThrottle(bucket: .graphQL, retryAt: Date(timeIntervalSince1970: 1_791_594_000))
        try await fixture.state.publish(.status(.refreshing), scope: .status, generation: generation)
        try await fixture.state.publish(.status(.throttled(throttle)), scope: .status, generation: generation)
        try await assertAsyncEqual(.changed(notifications: [])) { try await progress.synchronize() }
        await assertAsyncEqual(.status(.throttled(throttle))) { await progress.snapshot }
        try await assertAsyncEqual(.kept) { try await fast.synchronize() }
        for number in 2...4 { try await fixture.state.publish(notification(number), generation: generation) }
        try await assertAsyncEqual(.changed(notifications: [])) { try await slow.synchronize() }
        await assertAsyncEqual(4) { await slow.checkpoint?.revision }
        let late = BackendXPCSubscriptionClient(client: fixture.client, scope: .notifications)
        try await assertAsyncEqual(.changed(notifications: [])) { try await late.synchronize() }
        await assertAsyncEqual(4) { await late.checkpoint?.revision }
        await fixture.state.replaceAccountGeneration()
        try await assertAsyncEqual(.changed(notifications: [])) { try await progress.synchronize() }
        await assertAsyncEqual(.status(.signedOut)) { await progress.snapshot }
        await expectFailure(.staleGeneration) { try await fixture.state.publish(event, generation: generation) }
        await assertAsyncEqual([]) { await fixture.http.routes }
        await fixture.client.shutdown()
    }

    func testLostCommentReplyConfirmsNewCommentWithSameSecondTimestamp() async throws {
        let confirmed = try await reconcileLostComment(showPostedComment: true)
        XCTAssertEqual(confirmed?.id, BackendXPCHTTPFixture.postedCommentID)
        XCTAssertEqual(confirmed?.createdAt, Date(timeIntervalSince1970: 1_791_590_400))
    }

    func testLostCommentReplyDoesNotConfirmKnownIdenticalComment() async throws {
        let confirmed = try await reconcileLostComment(showPostedComment: false)
        XCTAssertNil(confirmed)
    }

    private func reconcileLostComment(showPostedComment: Bool) async throws -> BackendXPCComment? {
        let dropNextReply = OSAllocatedUnfairLock(initialState: false)
        let fixture = try await Fixture.signed(dropNextReply: dropNextReply)
        defer { fixture.listener?.invalidate() }
        let generation = await fixture.state.generation
        let reference = try await loadReference(fixture, generation: generation)
        let command = UUID()
        let draft = PRCommentConfirmation(
            body: "Retain this draft", started: Date(timeIntervalSince1970: 1_791_590_400.8),
            knownIDs: [BackendXPCHTTPFixture.knownCommentID]
        )
        await fixture.http.seedKnownComment(draft.body, showPostedComment: showPostedComment)
        let comment = BackendXPCOperation.write(.addComment(reference, body: draft.body), generation: generation)
        dropNextReply.withLock { $0 = true }
        await expectFailure(.uncertain(command: command)) { try await fixture.client.send(comment, id: command) }
        await expectFailure(.alreadySubmitted) { try await fixture.client.send(comment, id: command) }
        let read = BackendXPCOperation.read(.confirmComment(reference, confirmation: draft), generation: generation)
        let result = try await fixture.client.send(read)
        guard case .read(.confirmedComment(let confirmed), _) = result else { throw BackendXPCFailure.invalidMessage }
        await assertAsyncEqual(1) { await fixture.http.routes.filter { $0 == .comment }.count }
        await assertAsyncEqual(1) { await fixture.http.routes.filter { $0 == .confirmation }.count }
        await assertAsyncEqual(2) { await fixture.http.routes.filter { $0 == .listing }.count }
        await fixture.client.shutdown()
        return confirmed
    }

    func testCancelsFeatureAndFencesAccountAndConfigurationRaces() async throws {
        let fixture = try await Fixture.signed()
        defer { fixture.listener?.invalidate() }
        for fence in ["cancel", "settings", "account"] {
            await fixture.http.holdNextDiscovery()
            let generation = await fixture.state.generation
            let task = Task { try await fixture.client.send(.read(.repositories(after: nil), generation: generation)) }
            let deadline = ContinuousClock.now.advanced(by: .seconds(5))
            while !(await fixture.http.discoveryIsPending), ContinuousClock.now < deadline {
                try await Task.sleep(for: .milliseconds(5))
            }
            await assertAsyncEqual(true) { await fixture.http.discoveryIsPending }
            switch fence {
            case "cancel":
                task.cancel()
                do { _ = try await task.value; XCTFail("Cancelled feature unexpectedly completed") }
                catch is CancellationError {}
            case "settings":
                await fixture.state.replaceConfigurationGeneration()
                await expectFailure(.staleGeneration) { try await task.value }
            default:
                await fixture.state.replaceAccountGeneration()
                await expectFailure(.staleGeneration) { try await task.value }
            }
            await fixture.http.releaseDiscovery()
        }
        await fixture.client.shutdown()
    }

    func testIncompatibleHelloAndReplacementReverifyBeforeFeatures() async throws {
        let fixture = try await Fixture.loopback(versions: .init(minimum: 1, maximum: 1))
        await expectFailure(.incompatibleVersion) { try await fixture.client.ready() }
        XCTAssertEqual(fixture.link?.featureCount, 0)
        await assertAsyncEqual([]) { await fixture.http.routes }

        let current = try await Fixture.loopback()
        let generation = await current.state.generation
        let reference = try await loadReference(current, generation: generation)
        let first = try await current.client.ready()
        let reloaded = BackendXPCState(runtime: current.runtime)
        let newGeneration = await reloaded.replaceAccountGeneration(signedIn: true)
        await current.link?.replaceService(with: reloaded)
        // This simulates the replacement receiving one old ciphertext before loss is reported.
        await expectFailure(.disconnected) { try await current.client.send(.read(.repositories(after: nil), generation: generation)) }
        let next = try await current.client.ready()
        XCTAssertNotEqual(first.incarnation, next.incarnation)
        await expectFailure(.expiredReference) { try await current.client.send(.read(.conversation(reference, after: nil), generation: newGeneration)) }
        await assertAsyncEqual([.listing, .listing]) { await current.http.routes }
        await current.client.shutdown()
    }

    func testRetiredConfigureWaiterCannotAcknowledgeAReplacementAccountEarly() async throws {
        let runtime = ConfigurationGate()
        defer { Task { await runtime.releaseAll() } }
        let state = BackendXPCState(runtime: runtime, requiresSessionInstallation: true)
        func install(account: UUID) async throws -> UUID {
            let connection = UUID()
            let session = XPCServiceSession()
            try await state.attach(connection)
            session.authorizeHandshake()
            let offer = try XCTUnwrap(session.prepare())
            let material = XPCSessionMaterial(accessToken: "fixture-token", tokenType: "Bearer", expiresAt: nil)
            let accepted = await state.install(try material.seal(for: offer, generation: account), on: session, connection: connection)
            XCTAssertTrue(accepted)
            return connection
        }

        let change = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: BackendXPCConfiguration(AppSettings()), retiredNotificationScopes: []
        )
        let oldAccount = UUID()
        let oldConnection = try await install(account: oldAccount)
        let oldGeneration = await state.generation
        let old = Task {
            await state.dispatch(.init(id: UUID(), version: BackendXPCVersionRange.current.maximum,
                                       operation: .configure(change, generation: oldGeneration)), connection: oldConnection)
        }
        try await runtime.waitForPreparation(oldAccount)

        let newAccount = UUID()
        let newConnection = try await install(account: newAccount)
        let newGeneration = await state.generation
        let replacement = Task {
            await state.dispatch(.init(id: UUID(), version: BackendXPCVersionRange.current.maximum,
                                       operation: .configure(change, generation: newGeneration)), connection: newConnection)
        }
        try await runtime.waitForPreparation(newAccount)
        await runtime.release(oldAccount)
        let oldReply = await old.value
        XCTAssertEqual(oldReply, .failed(.disconnected))

        let preparingGeneration = await state.generation
        let retry = Task {
            let result = await state.dispatch(.init(id: UUID(), version: BackendXPCVersionRange.current.maximum,
                                                   operation: .configure(change, generation: preparingGeneration)), connection: newConnection)
            await runtime.recordRetryReply()
            return result
        }
        try await Task.sleep(for: .milliseconds(30))
        let repliedEarly = await runtime.retryReplied
        XCTAssertFalse(repliedEarly)
        await runtime.release(newAccount)
        let ready = await replacement.value
        let retried = await retry.value
        XCTAssertEqual(ready, retried)
        guard case .configured(let checkpoint) = ready else { return XCTFail("Replacement setup did not complete") }
        XCTAssertEqual(checkpoint.generation.account, newAccount)
    }

    func testDashboardKeepsPartialAndStaleRowsThenRejectsAnOldReference() async throws {
        let fixture = try await Fixture.signed()
        defer { fixture.listener?.invalidate() }
        let generation = await fixture.state.generation
        let scope = BackendXPCScope.dashboard(.authored)
        let consumer = BackendXPCSubscriptionClient(client: fixture.client, scope: scope)
        let reference = try await loadReference(fixture, generation: generation)
        _ = try await consumer.synchronize()
        guard case .dashboard(.ready(let rows)) = await consumer.snapshot else { return XCTFail("Expected ready rows") }
        let warning = BackendXPCDashboardWarning(page: 0, index: 0, address: reference.address, field: .checks)
        try await fixture.state.publish(.dashboard(.partial(rows, warnings: [warning])), scope: scope, generation: generation)
        _ = try await consumer.synchronize()
        await assertAsyncEqual(.dashboard(.partial(rows, warnings: [warning]))) { await consumer.snapshot }
        try await fixture.state.publish(.dashboard(.stale(lastGood: rows, reason: .unavailable)), scope: scope, generation: generation)
        _ = try await consumer.synchronize()
        await assertAsyncEqual(.dashboard(.stale(lastGood: rows, reason: .unavailable))) { await consumer.snapshot }
        try await fixture.state.publish(.dashboard(.empty), scope: scope, generation: generation)
        _ = try await consumer.synchronize()
        await assertAsyncEqual(.dashboard(.empty)) { await consumer.snapshot }
        await expectFailure(.staleReference) {
            try await fixture.client.send(.read(.conversation(reference, after: nil), generation: generation))
        }
        await expectFailure(.missingHead) {
            try await fixture.state.reference(scope: scope, address: reference.address, head: "")
        }
        await assertAsyncEqual([.listing, .listing]) { await fixture.http.routes }
        await fixture.client.shutdown()
    }

    func testReplayIsAtomicAndRejectsLateOrNoncontiguousEvents() throws {
        let scope = BackendXPCScope.notifications
        let generation = BackendXPCGeneration()
        let incarnation = UUID()
        let peer = BackendXPCPeer(
            connectionID: UUID(), incarnation: incarnation, version: BackendXPCVersionRange.current.maximum,
            capabilities: [.scopedState]
        )
        var replay = BackendXPCReplay(scope: scope)
        let cursor = { (revision: UInt64) in
            BackendXPCCursor(incarnation: incarnation, generation: generation, scope: scope, revision: revision)
        }
        XCTAssertEqual(replay.apply(.snapshot(.init(cursor: cursor(0), update: .snapshot(.notifications))), from: peer), .changed(notifications: []))
        let first = BackendXPCEvent(cursor: cursor(1), update: .notification(notification(1)))
        let gap = BackendXPCEvent(cursor: cursor(3), update: .notification(notification(3)))
        XCTAssertEqual(replay.apply(.events([first, gap]), from: peer), .resyncRequired)
        XCTAssertEqual(replay.cursor, cursor(0))
        XCTAssertEqual(replay.apply(.events([first, first]), from: peer), .changed(notifications: [notification(1)]))
        XCTAssertEqual(replay.apply(.events([first]), from: peer), .kept)
        var advanced = generation
        advanced.epoch += 1
        let reset = BackendXPCCursor(incarnation: incarnation, generation: advanced, scope: scope, revision: 0)
        XCTAssertEqual(replay.apply(.snapshot(.init(cursor: reset, update: .snapshot(.notifications))), from: peer), .changed(notifications: []))
        XCTAssertEqual(replay.apply(.events([gap]), from: peer), .kept)
        XCTAssertEqual(replay.cursor, reset)
    }

    private func notification(_ number: Int) -> BackendXPCNotification {
        BackendXPCNotification(id: UUID(uuidString: "00000000-0000-0000-0000-00000000000\(number)")!,
                               address: .init(owner: "fixture", repository: "project", number: number),
                               kind: .approved, occurredAt: Date(timeIntervalSince1970: 1_791_590_400))
    }

    private func loadReference(_ fixture: Fixture, generation: BackendXPCGeneration) async throws -> BackendXPCReference {
        _ = try await fixture.client.send(.refresh(.authored, generation: generation))
        let dashboard = BackendXPCSubscriptionClient(client: fixture.client, scope: .dashboard(.authored))
        _ = try await dashboard.synchronize()
        let snapshot = await dashboard.snapshot
        await dashboard.close()
        guard case .dashboard(.ready(let rows)) = snapshot else { throw BackendXPCFailure.unavailable }
        return try XCTUnwrap(rows.first { $0.address.number == 1 }?.reference)
    }

    private func assertAsyncEqual<Value: Equatable>(_ expected: Value, value: () async throws -> Value,
        file: StaticString = #filePath, line: UInt = #line
    ) async rethrows {
        let result = try await value()
        XCTAssertEqual(result, expected, file: file, line: line)
    }

    private func expectFailure<Value>(_ expected: BackendXPCFailure, _ operation: () async throws -> Value,
        file: StaticString = #filePath, line: UInt = #line
    ) async {
        do { _ = try await operation(); XCTFail("Expected \(expected)", file: file, line: line) }
        catch { XCTAssertEqual(error as? BackendXPCFailure, expected, "\(error)", file: file, line: line) }
    }
}
