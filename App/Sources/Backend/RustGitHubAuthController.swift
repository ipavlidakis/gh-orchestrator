import Foundation
import GHOrchestratorCore
import Observation

/// Presents the signed Rust helper's session state to the existing native shell.
@MainActor
@Observable
final class RustGitHubAuthController: GitHubAuthControlling {
    private let host: RustFrontendBackendHost
    private let onSessionChanged: @MainActor () -> Void
    @ObservationIgnored private var work: Task<Void, Never>?
    private(set) var state: GitHubAuthenticationState
    var isSessionAvailable: Bool {
        if case .authenticated = state { return true }
        return false
    }

    init(
        host: RustFrontendBackendHost, onSessionChanged: @escaping @MainActor () -> Void
    ) {
        self.host = host
        self.onSessionChanged = onSessionChanged
        state = .signedOut
        startSignIn()
    }

    deinit { work?.cancel() }

    func startSignIn() {
        state = .authorizing(userCode: nil, verificationURI: nil)
        run { [host] in try await host.connectGitHubCLI() }
    }

    func signOut() {
        state = .signedOut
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
                self.state = username.map(GitHubAuthenticationState.authenticated) ?? .signedOut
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
