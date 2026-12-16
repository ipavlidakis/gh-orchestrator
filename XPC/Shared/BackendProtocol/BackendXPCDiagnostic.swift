import Foundation
import GitHubCoreModels

/// Carries the existing sanitized diagnostic record without credentials or request contents.
struct BackendXPCDiagnostic: Codable, Equatable, Sendable {
    let id: UUID
    let timestamp: Date
    let method: String
    let endpoint: String
    let status: Int?
    let rateLimit: GitHubRateLimitStatus?
    let errorMessage: String?
    let operation: String?
    let duration: Duration?
    let responseBytes: Int?

    init(_ record: GitHubRequestRecord) {
        id = record.id
        timestamp = record.timestamp
        method = record.method
        endpoint = record.endpoint
        status = record.statusCode
        rateLimit = record.rateLimit
        errorMessage = record.errorMessage
        operation = record.operation
        duration = record.transportDuration
        responseBytes = record.decodedResponseBytes
    }

    var record: GitHubRequestRecord {
        .init(
            id: id, timestamp: timestamp, method: method, endpoint: endpoint, statusCode: status,
            rateLimit: rateLimit, errorMessage: errorMessage, isAuthenticated: true, operation: operation,
            transportDuration: duration, decodedResponseBytes: responseBytes
        )
    }
}
