import Foundation
import GHOrchestratorCore

/// One storage image for the opt-in OAuth fixture. Legacy readers see only the
/// committed session. The stage and commit receipt are internal storage metadata.
struct OAuthCredentialImage: Codable, Equatable, Sendable {
    struct Stage: Codable, Equatable, Sendable {
        let id: UUID
        let session: GitHubSession
    }

    var session: GitHubSession?
    var committedAuthorization: UUID? = nil
    var stage: Stage? = nil
}

/// An adapter must atomically replace the complete image or leave the previous
/// one durable. It must compare the expected image and call authorize exactly
/// once under the same serialization, immediately before replacement. A thrown
/// acknowledgement can follow a durable swap. Readers must still see one whole
/// image. The ordinary Keychain store does not implement this contract.
protocol OAuthCredentialImageStorage: Sendable {
    func read() throws -> OAuthCredentialImage
    func replace(
        _ expected: OAuthCredentialImage, with replacement: OAuthCredentialImage,
        authorizing authorize: () throws -> Void
    ) throws
}

protocol AppProvisionalOAuthCredentialStore: GitHubCredentialStore {
    func stage(_ session: GitHubSession, authorization: UUID) throws
    func promote(_ authorization: UUID, authorizing authorize: () throws -> Void) throws
    func didCommit(_ authorization: UUID, session: GitHubSession) throws -> Bool
    func discardStage(authorization: UUID?) throws
}

/// Used by the signed fixture through injected synthetic storage. The production
/// app continues to construct its existing GitHubCredentialStore.
struct ProvisionalOAuthCredentialStore: AppProvisionalOAuthCredentialStore {
    let storage: any OAuthCredentialImageStorage

    func loadSession() throws -> GitHubSession? {
        try storage.read().session
    }

    func saveSession(_ session: GitHubSession) throws {
        try replaceSession(session)
    }

    func deleteSession() throws {
        try replaceSession(nil)
    }

    func stage(_ session: GitHubSession, authorization: UUID) throws {
        let current = try storage.read()
        var next = current
        next.stage = .init(id: authorization, session: session)
        try storage.replace(current, with: next, authorizing: {})
    }

    func promote(_ authorization: UUID, authorizing authorize: () throws -> Void) throws {
        let current = try storage.read()
        guard let stage = current.stage, stage.id == authorization else { throw CancellationError() }
        try storage.replace(current, with: .init(session: stage.session, committedAuthorization: authorization), authorizing: authorize)
    }

    func didCommit(_ authorization: UUID, session: GitHubSession) throws -> Bool {
        let current = try storage.read()
        return current.committedAuthorization == authorization && current.session == session
    }

    func discardStage(authorization: UUID? = nil) throws {
        let current = try storage.read()
        guard let stage = current.stage, authorization == nil || stage.id == authorization else { return }
        var next = current
        next.stage = nil
        try storage.replace(current, with: next, authorizing: {})
    }

    private func replaceSession(_ session: GitHubSession?) throws {
        let current = try storage.read()
        try storage.replace(current, with: .init(session: session), authorizing: {})
    }
}
