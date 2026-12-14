import AppKit
import Foundation
import Synchronization
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore
import GitHubCore

@MainActor
final class ReleaseUpdateCheckerTests: XCTestCase {
    func testCheckForUpdatesReturnsLatestDMGReleaseWhenVersionIsNewer() async throws {
        let dmg = "GHOrchestrator-1.2.0.dmg"
        let checksum = "\(dmg).sha256.txt"
        let transport = AppGitHubFixtureTransport([
            .init(releasePayload(
                tagName: "v1.2.0",
                assets: [
                    assetPayload(name: "other.sha256.txt", url: "https://downloads.example.test/other.sha256.txt"),
                    assetPayload(name: dmg, url: "https://downloads.example.test/\(dmg)"),
                    assetPayload(name: checksum, url: "https://downloads.example.test/\(checksum)"),
                ]
            ))
        ])
        let result = try await checker(transport).checkForUpdates(currentVersion: "1.1.0")
        guard case .updateAvailable(let update) = result else {
            return XCTFail("Expected an available update.")
        }

        XCTAssertEqual(update.version, "1.2.0")
        XCTAssertEqual(update.releaseName, "GHOrchestrator 1.2.0")
        XCTAssertEqual(update.releaseNotes, "Release notes")
        XCTAssertEqual(update.downloadAsset.name, dmg)
        XCTAssertEqual(update.checksumAsset.name, checksum)
        let request = await transport.requests.first
        XCTAssertEqual(request?.url?.absoluteString, "https://api.example.test/repos/ipavlidakis/gh-orchestrator/releases/latest")
        XCTAssertEqual(request?.httpMethod, "GET")
        XCTAssertNil(request?.value(forHTTPHeaderField: "Authorization"))
    }

    func testCheckForUpdatesReturnsUpToDateWhenLatestVersionIsNotNewer() async throws {
        let transport = AppGitHubFixtureTransport([.init(releasePayload(tagName: "1.2.0", assets: []))])
        let result = try await checker(transport).checkForUpdates(currentVersion: "1.2.0")
        XCTAssertEqual(result, .upToDate(currentVersion: "1.2.0"))
    }

    func testCheckForUpdatesRequiresChecksumAssetForNewerRelease() async throws {
        let dmg = "GHOrchestrator-1.2.0.dmg"
        let transport = AppGitHubFixtureTransport([
            .init(releasePayload(
                tagName: "1.2.0",
                assets: [assetPayload(name: dmg, url: "https://downloads.example.test/\(dmg)")]
            ))
        ])

        do {
            _ = try await checker(transport).checkForUpdates(currentVersion: "1.1.0")
            XCTFail("Expected missing checksum failure.")
        } catch let error as SoftwareUpdateCheckError {
            XCTAssertEqual(error, .missingChecksumAsset(dmg))
        }
    }

    func testCheckForUpdatesRejectsInvalidCurrentVersionBeforeRequestingGitHub() async throws {
        let transport = AppGitHubFixtureTransport()
        do {
            _ = try await checker(transport).checkForUpdates(currentVersion: "debug")
            XCTFail("Expected invalid current version failure.")
        } catch let error as SoftwareUpdateCheckError {
            XCTAssertEqual(error, .invalidCurrentVersion("debug"))
        }
        let requests = await transport.requests
        XCTAssertTrue(requests.isEmpty)
    }

    func testCheckForUpdatesPreservesTheGitHubStatusAndMessage() async throws {
        let transport = AppGitHubFixtureTransport([.init(#"{"message":"release missing"}"#, status: 404)])
        do {
            _ = try await checker(transport).checkForUpdates(currentVersion: "1.1.0")
            XCTFail("Expected GitHub request failure.")
        } catch let error as SoftwareUpdateCheckError {
            XCTAssertEqual(error, .requestFailed(statusCode: 404, message: "release missing"))
        }
    }

    func testStartupSharesAnInFlightReadWithManualAndWakeRequests() async {
        let transport = AppGitHubFixtureTransport([.init(availableRelease())])
        let gatedTransport = GatedUpdateTransport(transport)
        let sleeper = UpdateSleeper()
        let wakes = NotificationCenter()
        let model = makeModel(checker(gatedTransport), sleeper: sleeper, wakes: wakes)
        model.startAutomaticChecks()
        defer { model.stopAutomaticChecks() }

        await waitUntil { await sleeper.delays == [.seconds(5)] }
        let requestsBeforeStartup = await transport.requests
        XCTAssertTrue(requestsBeforeStartup.isEmpty)
        await sleeper.finish(.seconds(5))
        await waitUntil { await transport.requests.count == 1 }
        XCTAssertEqual(model.state, .checking)

        model.requestCheckForUpdates()
        model.requestCheckForUpdates()
        await postWake(to: wakes)
        let requestsWhileChecking = await transport.requests
        XCTAssertEqual(requestsWhileChecking.count, 1)

        await gatedTransport.releaseFirstResponse()
        await waitUntil { model.availableUpdate != nil }
        XCTAssertEqual(model.availableUpdate?.version, "1.2.0")
        let requestsAfterChecking = await transport.requests
        XCTAssertEqual(requestsAfterChecking.count, 1)
    }

    func testManualSuccessSkipsStartupAndFreshWakeThenStaleWakeReuses304() async {
        let validator = #"W/"release-1""#
        let transport = AppGitHubFixtureTransport([
            .init(availableRelease(), headers: ["ETag": validator]),
            .init("", status: 304),
        ])
        let initialTime = Date(timeIntervalSince1970: 1_800_000_000)
        let clock = Mutex(initialTime)
        let now: @Sendable () -> Date = { clock.withLock { $0 } }
        let log = GitHubRequestLogModel()
        let sleeper = UpdateSleeper()
        let wakes = NotificationCenter()
        let model = makeModel(checker(transport, metrics: log, now: now), sleeper: sleeper, wakes: wakes, now: now)
        model.startAutomaticChecks()
        defer { model.stopAutomaticChecks() }

        await model.checkForUpdatesNow()
        let offer = model.availableUpdate
        XCTAssertNotNil(offer)
        XCTAssertEqual(model.lastCheckedAt, initialTime)
        await waitUntil { await sleeper.delays == [.seconds(5)] }
        await sleeper.finish(.seconds(5))
        await waitUntil { await sleeper.delays == [.seconds(5), .seconds(86_400)] }

        clock.withLock { $0 = initialTime.addingTimeInterval(299) }
        await postWake(to: wakes)
        XCTAssertEqual(model.availableUpdate, offer)
        let freshRequests = await transport.requests
        XCTAssertEqual(freshRequests.count, 1)
        XCTAssertEqual(model.lastCheckedAt, initialTime)

        clock.withLock { $0 = initialTime.addingTimeInterval(300) }
        await postWake(to: wakes)
        await waitUntil { model.lastCheckedAt == now() }
        XCTAssertEqual(model.availableUpdate, offer)
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [nil, validator])
        XCTAssertEqual(log.records.map(\.statusCode), [304, 200])
        XCTAssertEqual(log.records.first?.decodedResponseBytes, 0)
    }

    func testMissingValidatorSurfacesUnmatched304AndManualCheckRecovers() async {
        let validator = #""release-1""#
        let transport = AppGitHubFixtureTransport([
            .init(availableRelease(), headers: ["ETag": validator]),
            .init(availableRelease(tag: "v1.3.0")),
            .init("", status: 304),
            .init(availableRelease(tag: "v1.4.0")),
        ])
        let model = makeModel(checker(transport))

        await model.checkForUpdatesNow()
        await model.checkForUpdatesNow()
        XCTAssertEqual(model.availableUpdate?.version, "1.3.0")
        await model.checkForUpdatesNow()
        guard case .failed(let message) = model.state else {
            return XCTFail("Expected failure for a 304 without a validator.")
        }
        XCTAssertTrue(message.contains("without a cached representation"))
        await model.checkForUpdatesNow()
        XCTAssertEqual(model.availableUpdate?.version, "1.4.0")
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "If-None-Match") }, [nil, validator, nil, nil])
    }

    func testBackgroundFailurePreservesOfferAndRetriesOnceBeforeManualRecovery() async {
        let transport = AppGitHubFixtureTransport([
            .init(availableRelease()),
            .init(#"{"message":"temporarily unavailable"}"#, status: 503),
            .init(#"{"message":"still unavailable"}"#, status: 503),
            .init(availableRelease(tag: "v1.3.0")),
        ])
        let initialTime = Date(timeIntervalSince1970: 1_800_000_000)
        let clock = Mutex(initialTime)
        let now: @Sendable () -> Date = { clock.withLock { $0 } }
        let sleeper = UpdateSleeper()
        let wakes = NotificationCenter()
        let model = makeModel(checker(transport), sleeper: sleeper, wakes: wakes, now: now)
        await model.checkForUpdatesNow()
        let offer = model.availableUpdate

        model.startAutomaticChecks()
        defer { model.stopAutomaticChecks() }
        clock.withLock { $0 = initialTime.addingTimeInterval(300) }
        await postWake(to: wakes)
        await waitUntil { await sleeper.delays.contains(.seconds(60)) }
        XCTAssertEqual(model.availableUpdate, offer)
        XCTAssertEqual(model.lastCheckedAt, initialTime)

        await postWake(to: wakes)
        let requestsBeforeRetry = await transport.requests
        XCTAssertEqual(requestsBeforeRetry.count, 2)
        clock.withLock { $0 = initialTime.addingTimeInterval(360) }
        await sleeper.finish(.seconds(60))
        await waitUntil {
            let requests = await transport.requests
            return requests.count >= 3 && model.availableUpdate == offer
        }

        await postWake(to: wakes)
        XCTAssertEqual(model.availableUpdate, offer)
        let requestsAfterRetry = await transport.requests
        XCTAssertEqual(requestsAfterRetry.count, 3)
        let delays = await sleeper.delays
        XCTAssertEqual(delays.filter { $0 == .seconds(60) }.count, 1)

        await model.checkForUpdatesNow()
        XCTAssertEqual(model.availableUpdate?.version, "1.3.0")
    }

    func testSavedDisabledPreferenceSkipsStartupAndWakeButAllowsManualCheck() async {
        let transport = AppGitHubFixtureTransport([.init(availableRelease())])
        let settings = makeSettingsStore()
        settings.settings.automaticallyCheckForUpdates = false
        let sleeper = UpdateSleeper()
        let wakes = NotificationCenter()
        let model = makeModel(checker(transport), store: settings, sleeper: sleeper, wakes: wakes)
        model.startAutomaticChecks()
        defer { model.stopAutomaticChecks() }

        await waitUntil { await sleeper.delays == [.seconds(5)] }
        await sleeper.finish(.seconds(5))
        await waitUntil { await sleeper.delays == [.seconds(5), .seconds(86_400)] }
        await postWake(to: wakes)
        XCTAssertEqual(model.state, .idle)
        let automaticRequests = await transport.requests
        XCTAssertTrue(automaticRequests.isEmpty)

        await model.checkForUpdatesNow()
        XCTAssertEqual(model.availableUpdate?.version, "1.2.0")
        let manualRequests = await transport.requests
        XCTAssertEqual(manualRequests.count, 1)
    }

    func testManualRetryBypassesAndCancelsThePendingBackgroundRetry() async {
        let transport = AppGitHubFixtureTransport([
            .init(#"{"message":"temporarily unavailable"}"#, status: 503),
            .init(availableRelease()),
        ])
        let sleeper = UpdateSleeper()
        let wakes = NotificationCenter()
        let model = makeModel(checker(transport), sleeper: sleeper, wakes: wakes)
        model.startAutomaticChecks()
        defer { model.stopAutomaticChecks() }

        await postWake(to: wakes)
        await waitUntil { await sleeper.delays.contains(.seconds(60)) }
        guard case .failed(let message) = model.state else {
            return XCTFail("Expected a visible error when there is no previous offer.")
        }
        XCTAssertTrue(message.contains("503"))
        XCTAssertTrue(message.contains("temporarily unavailable"))
        XCTAssertNil(model.lastCheckedAt)

        await model.checkForUpdatesNow()
        XCTAssertEqual(model.availableUpdate?.version, "1.2.0")
        await sleeper.finish(.seconds(60))
        await postWake(to: wakes)
        XCTAssertEqual(model.availableUpdate?.version, "1.2.0")
        let requests = await transport.requests
        XCTAssertEqual(requests.count, 2)
    }

    func testPublicThrottleDoesNotBlockSignedInReads() async throws {
        let transport = AppGitHubFixtureTransport([
            .init(#"{"message":"try later"}"#, status: 429, headers: ["Retry-After": "120"]),
            .init(#"{"id":1,"login":"fixture-user"}"#),
        ])
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let checker = checker(transport, credentials: SignedInCredentials(), now: { now })
        let model = makeModel(checker)
        await model.checkForUpdatesNow()
        guard case .failed(let message) = model.state else {
            return XCTFail("Expected the public throttle to surface.")
        }
        XCTAssertFalse(message.isEmpty)
        await model.checkForUpdatesNow()
        XCTAssertEqual(model.state, .failed(message))
        let account = try await checker.client.authenticatedUser()
        XCTAssertEqual(account.login, "fixture-user")
        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.url?.path }, ["/repos/ipavlidakis/gh-orchestrator/releases/latest", "/user"])
        XCTAssertEqual(requests.map { $0.value(forHTTPHeaderField: "Authorization") }, [nil, "Bearer fixture-token"])
    }

    private func checker(
        _ transport: any GitHubCore.GitHubHTTPTransport,
        credentials: any GitHubCredentialSource = UnusedCredentials(),
        metrics: (any GitHubCore.GitHubRequestMetricsRecording)? = nil,
        now: @escaping @Sendable () -> Date = { Date() }
    ) -> ReleaseUpdateChecker {
        ReleaseUpdateChecker(
            client: GitHubClient(
                transport: transport,
                credentialSource: credentials,
                apiBaseURL: URL(string: "https://api.example.test")!,
                graphQLURL: URL(string: "https://api.example.test/graphql")!,
                now: now,
                metricsRecorder: metrics,
                readPolicy: .standard
            ),
            repository: GitHubRepository(owner: "ipavlidakis", name: "gh-orchestrator")!
        )
    }

    private struct SignedInCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubCore.GitHubSession? {
            return GitHubCore.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
        }
    }

    private struct UnusedCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubCore.GitHubSession? {
            XCTFail("A public release request must not read the app's credentials.")
            return nil
        }
    }

    private func makeModel(
        _ checker: ReleaseUpdateChecker,
        store: SettingsStore? = nil,
        sleeper: UpdateSleeper = UpdateSleeper(),
        wakes: NotificationCenter = NotificationCenter(),
        now: @escaping () -> Date = { Date() }
    ) -> SoftwareUpdateModel {
        SoftwareUpdateModel(
            store: store ?? makeSettingsStore(),
            checker: checker,
            installer: RecordingSoftwareUpdateInstaller(),
            sleeper: sleeper,
            currentVersionProvider: { "1.1.0" },
            wakeNotificationCenter: wakes,
            now: now
        )
    }

    private func makeSettingsStore() -> SettingsStore {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        return SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
    }

    private func postWake(to notifications: NotificationCenter) async {
        notifications.post(name: NSWorkspace.didWakeNotification, object: nil)
        await withCheckedContinuation { continuation in
            DispatchQueue.main.async { continuation.resume() }
        }
    }

    private func waitUntil(
        file: StaticString = #filePath,
        line: UInt = #line,
        _ condition: () async -> Bool
    ) async {
        let deadline = ContinuousClock.now.advanced(by: .seconds(3))
        while ContinuousClock.now < deadline {
            if await condition() { return }
            try? await Task.sleep(for: .milliseconds(5))
        }
        XCTFail("Timed out waiting for the update fixture.", file: file, line: line)
    }

    private func availableRelease(tag: String = "v1.2.0") -> String {
        releasePayload(tagName: tag, assets: [
            assetPayload(name: "App.dmg", url: "https://downloads.example.test/App.dmg"),
            assetPayload(name: "App.dmg.sha256.txt", url: "https://downloads.example.test/App.dmg.sha256.txt"),
        ])
    }

    private func releasePayload(
        tagName: String,
        assets: [String]
    ) -> String {
        """
        {
          "tag_name": "\(tagName)",
          "name": "GHOrchestrator \(tagName.trimmingPrefix("v"))",
          "body": "Release notes",
          "html_url": "https://github.com/ipavlidakis/gh-orchestrator/releases/tag/\(tagName)",
          "published_at": "2026-04-15T08:00:00Z",
          "assets": [
            \(assets.joined(separator: ",\n"))
          ]
        }
        """

    }

    private func assetPayload(
        name: String,
        url: String
    ) -> String {
        """
        {
          "name": "\(name)",
          "browser_download_url": "\(url)",
          "size": 2048,
          "content_type": "application/octet-stream"
        }
        """
    }
}

private actor UpdateSleeper: DashboardSleepProviding {
    private(set) var delays: [Duration] = []
    private var pending: [Duration: AsyncStream<Void>.Continuation] = [:]

    func sleep(for duration: Duration) async throws {
        let (stream, continuation) = AsyncStream<Void>.makeStream()
        delays.append(duration)
        pending[duration] = continuation
        for await _ in stream {}
        try Task.checkCancellation()
    }

    func finish(_ duration: Duration) {
        pending.removeValue(forKey: duration)?.finish()
    }
}

private actor GatedUpdateTransport: GitHubCore.GitHubHTTPTransport {
    private let fixture: AppGitHubFixtureTransport
    private let gate = AsyncStream<Void>.makeStream()
    private var isFirst = true

    init(_ fixture: AppGitHubFixtureTransport) {
        self.fixture = fixture
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let waitForGate = isFirst
        isFirst = false
        let response = try await fixture.data(for: request)
        if waitForGate {
            for await _ in gate.stream {}
        }
        return response
    }

    func releaseFirstResponse() {
        gate.continuation.finish()
    }
}

private extension String {
    func trimmingPrefix(_ prefix: String) -> String {
        hasPrefix(prefix) ? String(dropFirst(prefix.count)) : self
    }
}
