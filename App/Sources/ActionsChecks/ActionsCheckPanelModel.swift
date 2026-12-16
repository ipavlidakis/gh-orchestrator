import Foundation
import GitHubCoreModels
import Observation

@MainActor
@Observable
final class ActionsCheckPanelModel {
    private let provider: any ActionsCheckProviding
    private let fetchDetails: @Sendable () async throws -> ActionsCheckDetails

    private(set) var details: ActionsCheckDetails?
    private(set) var detailError: String?
    private(set) var log: ActionsJobLog?
    private(set) var logError: String?
    private(set) var isLoadingLog = false
    private(set) var retryState = RetryState.idle
    private var logRequest: UUID?

    enum RetryState: Equatable {
        case idle, requesting, requested
        case failed(String)
    }

    init<Revision: Sendable>(
        provider: any ActionsCheckProviding<Revision>, revision: Revision, target: ActionsCheckTarget
    ) {
        self.provider = provider
        self.fetchDetails = { try await provider.loadActionsCheckDetails(for: revision, target: target) }
    }

    func loadDetails() async {
        guard details == nil else { return }
        detailError = nil
        do {
            let details = try await fetchDetails()
            try Task.checkCancellation()
            self.details = details
        } catch {
            guard !Task.isCancelled else { return }
            detailError = message(for: error)
        }
    }

    func loadLog() async {
        guard let details, details.canReadJobLog, !isLoadingLog else { return }
        let request = UUID()
        logRequest = request
        logError = nil
        isLoadingLog = true
        defer {
            if logRequest == request { isLoadingLog = false }
        }
        do {
            let result = try await provider.loadActionsJobLog(for: details)
            try Task.checkCancellation()
            guard logRequest == request else { return }
            log = result
        } catch {
            guard !Task.isCancelled, logRequest == request else { return }
            logError = message(for: error)
        }
    }

    func discardLog() {
        logRequest = nil
        log = nil
        logError = nil
        isLoadingLog = false
    }

    func retryFailedJobs() async -> Bool {
        guard let details, details.isFailedRun, details.viewerCanRetry, !details.retryLimitReached else { return false }
        guard retryState == .idle else { return false }
        retryState = .requesting
        do {
            try await provider.rerunFailedActionsJobs(for: details)
            retryState = .requested
            return true
        } catch {
            retryState = .failed(message(for: error))
            return false
        }
    }

    private func message(for error: any Error) -> String {
        error is CancellationError ? "The request was interrupted. Reopen Actions details to try again." : error.localizedDescription
    }
}
