import Foundation

public protocol SoftwareUpdateChecking: Sendable {
    func checkForUpdates(currentVersion: String) async throws -> SoftwareUpdateCheckResult
}

public enum SoftwareUpdateCheckResult: Equatable, Sendable {
    case upToDate(currentVersion: String)
    case updateAvailable(SoftwareUpdate)
}

public struct SoftwareUpdate: Equatable, Identifiable, Sendable {
    public var id: String { version }

    public let version: String
    public let releaseName: String
    public let releaseNotes: String?
    public let releaseURL: URL
    public let publishedAt: Date?
    public let downloadAsset: SoftwareUpdateAsset
    public let checksumAsset: SoftwareUpdateAsset

    public init(
        version: String,
        releaseName: String,
        releaseNotes: String? = nil,
        releaseURL: URL,
        publishedAt: Date? = nil,
        downloadAsset: SoftwareUpdateAsset,
        checksumAsset: SoftwareUpdateAsset
    ) {
        self.version = version
        self.releaseName = releaseName
        self.releaseNotes = releaseNotes
        self.releaseURL = releaseURL
        self.publishedAt = publishedAt
        self.downloadAsset = downloadAsset
        self.checksumAsset = checksumAsset
    }
}

public struct SoftwareUpdateAsset: Equatable, Sendable {
    public let name: String
    public let url: URL
    public let size: Int
    public let contentType: String?

    public init(
        name: String,
        url: URL,
        size: Int,
        contentType: String? = nil
    ) {
        self.name = name
        self.url = url
        self.size = size
        self.contentType = contentType
    }
}

public enum SoftwareUpdateCheckError: Error, Equatable, LocalizedError, Sendable {
    case invalidCurrentVersion(String)
    case invalidReleaseVersion(String)
    case missingDMGAsset(String)
    case missingChecksumAsset(String)
    case transportFailed(String)
    case requestFailed(statusCode: Int, message: String)
    case invalidResponse(String)

    public var errorDescription: String? {
        switch self {
        case .invalidCurrentVersion(let version):
            return "The current app version is not a valid release version: \(version)."
        case .invalidReleaseVersion(let version):
            return "The latest GitHub Release tag is not a valid release version: \(version)."
        case .missingDMGAsset(let tagName):
            return "GitHub Release \(tagName) does not include a DMG asset."
        case .missingChecksumAsset(let assetName):
            return "GitHub Release asset \(assetName) does not include a SHA-256 checksum asset."
        case .transportFailed(let message):
            return "GitHub release lookup failed: \(message)"
        case .requestFailed(let statusCode, let message):
            return "GitHub release lookup failed with status code \(statusCode): \(message)"
        case .invalidResponse(let message):
            return "GitHub returned an invalid release response: \(message)"
        }
    }
}
