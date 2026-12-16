import GitHubPublicReleases
import GitHubCoreModels
import Foundation
import GHOrchestratorCore

struct ReleaseUpdateChecker: SoftwareUpdateChecking {
    let client: GitHubPublicReleaseClient
    let repository: GitHubRepository

    func checkForUpdates(currentVersion: String) async throws -> SoftwareUpdateCheckResult {
        guard let current = SoftwareVersion(currentVersion) else {
            throw SoftwareUpdateCheckError.invalidCurrentVersion(currentVersion)
        }

        let release = try await latestRelease()

        guard let releaseVersion = SoftwareVersion(release.tagName) else {
            throw SoftwareUpdateCheckError.invalidReleaseVersion(release.tagName)
        }

        guard releaseVersion > current else {
            return .upToDate(currentVersion: currentVersion)
        }

        return .updateAvailable(try update(from: release))
    }

    private func latestRelease() async throws -> GitHubRelease {
        do {
            return try await client.latestPublicRelease(in: repository)
        } catch let error as GitHubCoreModels.GitHubAPIClientError {
            switch error {
            case .transportFailed(let message):
                throw SoftwareUpdateCheckError.transportFailed(message)
            case .requestFailed(let statusCode, let message):
                throw SoftwareUpdateCheckError.requestFailed(statusCode: statusCode, message: message)
            case .invalidResponse(let message):
                throw SoftwareUpdateCheckError.invalidResponse(message)
            default:
                throw error
            }
        }
    }

    private func update(from release: GitHubRelease) throws -> SoftwareUpdate {
        guard let dmgAsset = release.assets.first(where: { $0.name.lowercased().hasSuffix(".dmg") }) else {
            throw SoftwareUpdateCheckError.missingDMGAsset(release.tagName)
        }

        let expectedChecksumName = "\(dmgAsset.name).sha256.txt".lowercased()
        let checksumAsset = release.assets.first {
            $0.name.lowercased() == expectedChecksumName
        } ?? release.assets.first {
            $0.name.lowercased().hasSuffix(".sha256.txt")
        }

        guard let checksumAsset else {
            throw SoftwareUpdateCheckError.missingChecksumAsset(dmgAsset.name)
        }

        let displayVersion = Self.displayVersion(from: release.tagName)
        let releaseName = release.name?.trimmingCharacters(in: .whitespacesAndNewlines)
        let releaseNotes = release.body?.trimmingCharacters(in: .whitespacesAndNewlines)

        return SoftwareUpdate(
            version: displayVersion,
            releaseName: releaseName.flatMap { $0.isEmpty ? nil : $0 } ?? displayVersion,
            releaseNotes: releaseNotes?.isEmpty == false ? releaseNotes : nil,
            releaseURL: release.htmlURL,
            publishedAt: release.publishedAt,
            downloadAsset: updateAsset(from: dmgAsset),
            checksumAsset: updateAsset(from: checksumAsset)
        )
    }

    private func updateAsset(from asset: GitHubReleaseAsset) -> SoftwareUpdateAsset {
        SoftwareUpdateAsset(
            name: asset.name,
            url: asset.browserDownloadURL,
            size: asset.size,
            contentType: asset.contentType
        )
    }

    private static func displayVersion(from tagName: String) -> String {
        let trimmed = tagName.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased().hasPrefix("v") {
            return String(trimmed.dropFirst())
        }

        return trimmed
    }
}

private struct SoftwareVersion: Comparable {
    let components: [Int]

    init?(_ rawValue: String) {
        var value = rawValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if value.lowercased().hasPrefix("v") {
            value = String(value.dropFirst())
        }

        let baseVersion = value
            .split(whereSeparator: { $0 == "-" || $0 == "+" })
            .first

        guard let baseVersion else {
            return nil
        }

        let parsedComponents = baseVersion
            .split(separator: ".")
            .map(String.init)

        guard !parsedComponents.isEmpty else {
            return nil
        }

        var components: [Int] = []
        for component in parsedComponents {
            guard let value = Int(component) else {
                return nil
            }

            components.append(value)
        }

        self.components = components
    }

    static func < (lhs: SoftwareVersion, rhs: SoftwareVersion) -> Bool {
        let maxCount = max(lhs.components.count, rhs.components.count)

        for index in 0..<maxCount {
            let lhsComponent = index < lhs.components.count ? lhs.components[index] : 0
            let rhsComponent = index < rhs.components.count ? rhs.components[index] : 0

            if lhsComponent != rhsComponent {
                return lhsComponent < rhsComponent
            }
        }

        return false
    }
}
