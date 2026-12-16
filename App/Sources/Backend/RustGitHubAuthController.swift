import Foundation
import GHOrchestratorCore
import Observation

/// Presents the signed Rust helper's session state to the existing native shell.
@MainActor
@Observable
final class RustGitHubAuthController: GitHubAuthControlling {
    private let host: RustFrontendBackendHost
    private let configured: Bool
    private let urlOpener: any ExternalURLOpening
    private let onSessionChanged: @MainActor () -> Void
    @ObservationIgnored private var work: Task<Void, Never>?
    private(set) var state: GitHubAuthenticationState
    var isSessionAvailable: Bool {
        if case .authenticated = state { return true }
        return false
    }

    init(
        host: RustFrontendBackendHost, configured: Bool,
        urlOpener: any ExternalURLOpening = WorkspaceExternalURLOpener(),
        onSessionChanged: @escaping @MainActor () -> Void
    ) {
        self.host = host
        self.configured = configured
        self.urlOpener = urlOpener
        self.onSessionChanged = onSessionChanged
        state = configured ? .signedOut : .notConfigured
        if configured {
            run { try await host.connection.requestContext().username }
        }
    }

    deinit { work?.cancel() }

    func startSignIn() {
        guard configured else { return }
        state = .authorizing(userCode: nil, verificationURI: nil)
        run { [weak self, host] in
            try await host.authorizeSession { code, url in
                guard !Task.isCancelled, let self else { return }
                self.state = .authorizing(userCode: code, verificationURI: url)
                _ = self.urlOpener.open(url)
            }
        }
    }

    func signOut() {
        state = configured ? .signedOut : .notConfigured
        run { [host] in
            try await host.connection.signOut()
            return nil
        }
    }

    func sessionWasRejected() {
        guard isSessionAvailable else { return }
        state = .authFailure(message: BackendXPCFailure.signedOut.localizedDescription)
    }

    private func run(_ operation: @escaping @MainActor () async throws -> String?) {
        let retired = work
        retired?.cancel()
        work = Task { [weak self] in
            await retired?.value
            guard !Task.isCancelled, self != nil else { return }
            do {
                let username = try await operation()
                guard !Task.isCancelled, let self else { return }
                self.onSessionChanged()
                self.state = username.map(GitHubAuthenticationState.authenticated)
                    ?? (self.configured ? .signedOut : .notConfigured)
            } catch {
                guard !Task.isCancelled, let self else { return }
                switch RustFrontendBackendFailure(error) {
                case .backend(.signedOut): self.state = .signedOut
                case .helperUnavailable: self.state = .authFailure(message: "The bundled GitHub service is unavailable.")
                case .incompatibleHelper: self.state = .authFailure(message: BackendXPCFailure.incompatibleVersion.localizedDescription)
                case .connectionRejected: self.state = .authFailure(message: "The GitHub service could not be verified.")
                default: self.state = .authFailure(message: error.localizedDescription)
                }
            }
        }
    }
}
