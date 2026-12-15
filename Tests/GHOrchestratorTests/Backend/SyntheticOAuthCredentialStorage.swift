import Foundation
import GHOrchestratorCore
import Synchronization
import Testing
@testable import GHOrchestrator

/// Persisted bytes outlive any broker or storage handle in the restart fixtures.
final class SyntheticOAuthCredentialImage: Sendable {
    private let bytes: Mutex<Data>

    init(session: GitHubSession? = nil) throws {
        bytes = Mutex(try JSONEncoder().encode(OAuthCredentialImage(session: session)))
    }

    func legacySession() throws -> GitHubSession? {
        struct LegacyView: Decodable { let session: GitHubSession? }
        return try bytes.withLock { try JSONDecoder().decode(LegacyView.self, from: $0).session }
    }

    func read() throws -> OAuthCredentialImage {
        try bytes.withLock { try JSONDecoder().decode(OAuthCredentialImage.self, from: $0) }
    }

    func replace(
        _ expected: OAuthCredentialImage, with replacement: OAuthCredentialImage,
        authorizing authorize: () throws -> Void
    ) throws {
        let encoded = try JSONEncoder().encode(replacement)
        try bytes.withLock { durable in
            guard try JSONDecoder().decode(OAuthCredentialImage.self, from: durable) == expected else {
                throw SyntheticOAuthCredentialStorage.StorageError.staleImage
            }
            try authorize()
            durable = encoded
        }
    }
}

final class SyntheticOAuthCredentialStorage: OAuthCredentialImageStorage {
    enum Failure {
        case none
        case interruptedStage
        case rejectedPromotion
        case rejectedPromotionAndRecovery
        case lostPromotionAcknowledgement
        case lostAcknowledgementAndOutcome
        case rejectedRecovery
        case unreadable
    }

    enum Hold {
        case afterStage, beforePromotion, afterPromotion
    }

    enum StorageError: Error, Equatable {
        case staleImage, interrupted, promotionRejected, recoveryRejected, acknowledgementLost, unreadable, gateTimedOut
    }

    private struct Observations {
        var reads = 0
        var durableReplacements = 0
        var unavailable = false
    }

    private enum Transition {
        case stage, promotion, recovery, ordinaryWrite
    }

    private let image: SyntheticOAuthCredentialImage
    private let failure: Failure
    private let hold: Hold?
    private let observations = Mutex(Observations())
    private let entered = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    private let gate = DispatchSemaphore(value: 0)

    init(image: SyntheticOAuthCredentialImage, failure: Failure = .none, hold: Hold? = nil) {
        self.image = image
        self.failure = failure
        self.hold = hold
    }

    var readCount: Int { observations.withLock { $0.reads } }
    var durableReplacementCount: Int { observations.withLock { $0.durableReplacements } }

    func read() throws -> OAuthCredentialImage {
        try observations.withLock {
            $0.reads += 1
            if $0.unavailable || failure == .unreadable { throw StorageError.unreadable }
        }
        return try image.read()
    }

    func replace(
        _ expected: OAuthCredentialImage, with replacement: OAuthCredentialImage,
        authorizing authorize: () throws -> Void
    ) throws {
        let transition = transition(from: expected, to: replacement)
        switch transition {
        case .promotion:
            try pause(at: .beforePromotion)
            if failure == .rejectedPromotion || failure == .rejectedPromotionAndRecovery {
                throw StorageError.promotionRejected
            }
        case .recovery:
            if failure == .rejectedRecovery || failure == .rejectedPromotionAndRecovery {
                throw StorageError.recoveryRejected
            }
        case .stage, .ordinaryWrite:
            break
        }

        try image.replace(expected, with: replacement, authorizing: authorize)
        observations.withLock { $0.durableReplacements += 1 }
        switch transition {
        case .stage:
            try pause(at: .afterStage)
            if failure == .interruptedStage {
                observations.withLock { $0.unavailable = true }
                throw StorageError.interrupted
            }
        case .promotion:
            try pause(at: .afterPromotion)
            if failure == .lostAcknowledgementAndOutcome {
                observations.withLock { $0.unavailable = true }
            }
            if failure == .lostPromotionAcknowledgement || failure == .lostAcknowledgementAndOutcome {
                throw StorageError.acknowledgementLost
            }
        case .recovery, .ordinaryWrite:
            break
        }
    }

    func waitForHold() async throws {
        var iterator = entered.stream.makeAsyncIterator()
        try #require(await iterator.next() != nil)
    }

    func release() { gate.signal() }

    private func pause(at point: Hold) throws {
        guard point == hold else { return }
        entered.continuation.yield(())
        guard gate.wait(timeout: .now() + 10) == .success else { throw StorageError.gateTimedOut }
    }

    private func transition(from expected: OAuthCredentialImage, to replacement: OAuthCredentialImage) -> Transition {
        if replacement.stage != nil { return .stage }
        if let stage = expected.stage {
            if replacement.committedAuthorization == stage.id { return .promotion }
            if replacement.session == expected.session, replacement.committedAuthorization == expected.committedAuthorization {
                return .recovery
            }
        }
        return .ordinaryWrite
    }
}
