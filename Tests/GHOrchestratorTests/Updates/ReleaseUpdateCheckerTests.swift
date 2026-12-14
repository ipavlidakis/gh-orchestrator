import Foundation
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore
import GitHubCore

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

    private func checker(_ transport: AppGitHubFixtureTransport) -> ReleaseUpdateChecker {
        ReleaseUpdateChecker(
            client: GitHubClient(
                transport: transport,
                credentialSource: SignedInCredentials(),
                apiBaseURL: URL(string: "https://api.example.test")!,
                graphQLURL: URL(string: "https://api.example.test/graphql")!,
                now: { Date() }
            ),
            repository: GitHubRepository(owner: "ipavlidakis", name: "gh-orchestrator")!
        )
    }

    private struct SignedInCredentials: GitHubCredentialSource {
        func loadSession() throws -> GitHubCore.GitHubSession? {
            XCTFail("A public release request must not read the app's credentials.")
            return GitHubCore.GitHubSession(accessToken: "fixture-token", tokenType: "Bearer")
        }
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

private extension String {
    func trimmingPrefix(_ prefix: String) -> String {
        hasPrefix(prefix) ? String(dropFirst(prefix.count)) : self
    }
}
