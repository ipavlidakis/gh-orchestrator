import Foundation
import GitHubCoreModels
import Observation

@MainActor
@Observable
final class GitHubRequestLogModel: GitHubRequestMetricsRecording, @unchecked Sendable {
    private let maximumRecordCount: Int
    private var remoteAccount: UUID?
    private var seenRemoteRecords: Set<UUID> = []

    private(set) var records: [GitHubRequestRecord] = []

    init(maximumRecordCount: Int = 100) {
        self.maximumRecordCount = maximumRecordCount
    }

    var latestRateLimit: GitHubRateLimitStatus? {
        authenticatedRateLimits.first
    }

    var latestRateLimitsByResource: [GitHubRateLimitStatus] {
        var seenResources = Set<String>()
        var rateLimits: [GitHubRateLimitStatus] = []

        for rateLimit in authenticatedRateLimits {
            let resourceKey = rateLimit.resource.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()

            guard !resourceKey.isEmpty, seenResources.insert(resourceKey).inserted else {
                continue
            }

            rateLimits.append(rateLimit)
        }

        return rateLimits.sorted {
            $0.resource.localizedCaseInsensitiveCompare($1.resource) == .orderedAscending
        }
    }

    private var authenticatedRateLimits: [GitHubRateLimitStatus] {
        records.filter(\.isAuthenticated).compactMap(\.rateLimit)
    }

    var requestsWithRateLimitHeaderCount: Int {
        records.filter { $0.rateLimit != nil }.count
    }

    nonisolated func record(_ request: GitHubRequestRecord) async {
        await MainActor.run {
            guard !Task.isCancelled, request.isFromCurrentSession else { return }
            records.insert(request, at: 0)

            if records.count > maximumRecordCount {
                records.removeLast(records.count - maximumRecordCount)
            }
        }
    }

    func discardRetiredSessionRecords() {
        records.removeAll { !$0.isFromCurrentSession }
    }

    func discardAuthenticatedRecords() {
        records.removeAll(where: \.isAuthenticated)
        remoteAccount = nil
        seenRemoteRecords.removeAll()
    }

    func mergeRemote(_ received: [GitHubRequestRecord], account: UUID) {
        if remoteAccount != account {
            discardAuthenticatedRecords()
            remoteAccount = account
        }
        let fresh = received.filter { !seenRemoteRecords.contains($0.id) }
        seenRemoteRecords = Set(received.map(\.id))
        if !fresh.isEmpty {
            records = Array((fresh + records).sorted { $0.timestamp > $1.timestamp }.prefix(maximumRecordCount))
        }
    }

    func clear() {
        records.removeAll()
    }
}
