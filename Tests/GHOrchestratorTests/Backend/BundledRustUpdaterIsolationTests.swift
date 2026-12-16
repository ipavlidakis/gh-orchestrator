import GitHubCoreModels
#if RUST_BACKEND_BRIDGE_TESTS
import Darwin
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import GitHubCore
import struct GitHubCoreModels.URLSessionGitHubHTTPTransport
import Synchronization
import Testing
@testable import GHOrchestrator

struct BundledRustUpdaterIsolationTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func anonymousMetadataAndAssetsUseNeitherTheRustLeaseNorItsQuota() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_UPDATER_FIXTURE_URL"].flatMap(URL.init(string:)))
        try #require(XPCSessionMaterial.rustFixturePort(endpoint) != nil)
        let identity = try #require(XPCPeerIdentity())
        let runtime = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: [.rustIntegratedFixture])
        let credential = GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
        )
        let image = try SyntheticOAuthCredentialImage(session: credential)
        let store = ProvisionalOAuthCredentialStore(storage: SyntheticOAuthCredentialStorage(image: image))
        let publicTransport = URLSessionGitHubHTTPTransport(session: URLSession(configuration: .ephemeral))
        let app = SwiftGitHubBackend(configuration: .notConfigured, credentialStore: store, transport: publicTransport, apiBaseURL: endpoint)
        let repository = try #require(GitHubRepository(owner: "fixture", name: "project"))
        let updater = app.makePublicReleaseChecker(repository: repository)
        let releasePath = "/repos/fixture/project/releases/latest"
        let assetPath = "/assets/Fixture.dmg"
        let checksumPath = assetPath + ".sha256.txt"
        let check = RecordingInstaller()
        let installer = DMGSoftwareUpdateInstaller(processRunner: check)
        let account = UUID()

        await #expect(throws: BackendXPCFailure.signedOut) {
            _ = try await runtime.client.send(.rustFixtureRead(account: account), on: runtime.peer)
        }
        // The helper has negotiated a signed peer but cannot answer while suspended.
        // Use the ordinary public adapters without waiting for any XPC reply.
        do {
            let helper = runtime.channel.physicalConnection.processIdentifier
            try BundledRustBackendFixtureTests.verifyFixtureHelper(helper)
            try #require(kill(helper, SIGSTOP) == 0)
            defer { #expect(kill(helper, SIGCONT) == 0) }
            try await checkAssets(updater: updater, installer: installer)
        }

        try await runtime.install(account, endpoint: endpoint)
        for _ in 0..<2 {
            do {
                _ = try await runtime.client.send(.rustFixtureRead(account: account), on: runtime.peer)
                Issue.record("Expected an authenticated throttle")
            } catch BackendXPCFailure.throttled(let throttle) {
                #expect(throttle.bucket == .rest)
                #expect(throttle.retryAt.map { $0 > Date() } == true)
            }
        }
        try await checkAssets(updater: updater, installer: installer)
        let audit = try await runtime.audit(account)
        #expect(audit.attempts == 1 && audit.swiftEntries == 0)
        #expect(try await runtime.client.send(.retireAccount(account), on: runtime.peer) == .acknowledged)
        await runtime.client.shutdown()
        try store.deleteSession()

        guard case .updateAvailable(let update) = try await updater.checkForUpdates(currentVersion: "1.0.0") else {
            throw BackendXPCFailure.invalidMessage
        }
        let corrupt = SoftwareUpdate(
            version: update.version, releaseName: update.releaseName, releaseNotes: update.releaseNotes,
            releaseURL: update.releaseURL, publishedAt: update.publishedAt, downloadAsset: update.downloadAsset,
            checksumAsset: .init(name: "wrong.sha256.txt", url: endpoint.appending(path: "assets/wrong.sha256.txt"), size: 65)
        )
        await #expect(throws: SoftwareUpdateInstallError.checksumMismatch) { try await installer.install(corrupt) }
        #expect(check.attachments.withLock { $0 } == [Data("fixture-dmg-bytes".utf8), Data("fixture-dmg-bytes".utf8)])

        let (data, _) = try await publicTransport.data(for: URLRequest(url: endpoint.appending(path: "trace")))
        let traffic = try JSONDecoder().decode([Call].self, from: data)
        #expect(traffic.map(\.target) == [releasePath, assetPath, checksumPath, "/user", releasePath, assetPath, checksumPath,
                                         releasePath, assetPath, "/assets/wrong.sha256.txt"])
        #expect(traffic.allSatisfy { $0.method == "GET" && !$0.cookie && $0.bytes > 0 })
        let authenticated = traffic.filter(\.authenticated)
        let releaseCalls = traffic.filter { $0.target == releasePath }
        #expect(authenticated.map(\.status) == [429])
        #expect(authenticated.map(\.quota) == ["5000"])
        #expect(releaseCalls.map(\.quota) == ["60", "60", "60"])
        #expect(traffic.filter { !$0.authenticated }.allSatisfy { $0.status == 200 })
    }

    @MainActor
    private func checkAssets(updater: ReleaseUpdateChecker, installer: DMGSoftwareUpdateInstaller) async throws {
        guard case .updateAvailable(let update) = try await updater.checkForUpdates(currentVersion: "1.0.0") else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(update.version == "999.0.1")
        #expect(update.checksumAsset.name == "Fixture.dmg.sha256.txt")
        await #expect(throws: InstallProbe.mountBoundary) { try await installer.install(update) }
    }

    private enum InstallProbe: Error, Equatable { case mountBoundary }

    private final class RecordingInstaller: ProcessRunner {
        let attachments = Mutex<[Data]>([])

        func run(_ command: ProcessCommand) throws -> ProcessOutput {
            #expect(command.command == "hdiutil")
            if command.arguments.first == "attach", command.arguments.count > 1 {
                let bytes = try Data(contentsOf: URL(fileURLWithPath: command.arguments[1]))
                attachments.withLock { $0.append(bytes) }
                throw InstallProbe.mountBoundary
            }
            return .init(exitCode: 0, standardOutput: "", standardError: "")
        }
    }

    private struct Call: Decodable {
        let target: String
        let method: String
        let status: Int
        let bytes: Int
        let authenticated: Bool
        let cookie: Bool
        let quota: String?
    }
}
#endif
