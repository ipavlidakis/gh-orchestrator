import AppKit
import GHOrchestratorCore
#if !RUST_ONLY_BACKEND
import struct GitHubCore.OAuthAppConfiguration
#endif

@MainActor
protocol GitHubAuthControlling: AnyObject {
    var state: GitHubAuthenticationState { get }
    func startSignIn()
    func signOut()
}

#if !RUST_ONLY_BACKEND
@MainActor
final class GitHubAuthController: GitHubAuthControlling {
    private let backend: SwiftGitHubBackend
    private let urlOpener: any ExternalURLOpening

    init(
        backend: SwiftGitHubBackend,
        urlOpener: any ExternalURLOpening = WorkspaceExternalURLOpener()
    ) {
        self.backend = backend
        self.urlOpener = urlOpener
    }

    var state: GitHubAuthenticationState {
        switch backend.authentication {
        case .notConfigured:
            .notConfigured
        case .signedOut:
            .signedOut
        case .authorizing(let userCode, let verificationURI):
            .authorizing(userCode: userCode, verificationURI: verificationURI)
        case .authenticated(let username):
            .authenticated(username: username)
        case .failed(let error):
            .authFailure(message: error.localizedDescription)
        }
    }

    func startSignIn() {
        backend.startSignIn { [urlOpener] url in
            _ = urlOpener.open(url)
        }
    }

    func cancelSignIn() {
        backend.cancelSignIn()
    }

    func signOut() {
        backend.signOut()
    }
}

extension OAuthAppConfiguration {
    /// The reference build's device flow. Set `GH_ORCHESTRATOR_GITHUB_CLIENT_ID` when you run that build.
    static func legacyReference(
        clientID: String? = ProcessInfo.processInfo.environment["GH_ORCHESTRATOR_GITHUB_CLIENT_ID"]
    ) -> OAuthAppConfiguration? {
        let configuration = OAuthAppConfiguration(
            clientID: clientID ?? "", scopes: ["repo"],
            deviceCodeURL: URL(string: "https://github.com/login/device/code")!,
            accessTokenURL: URL(string: "https://github.com/login/oauth/access_token")!
        )
        return configuration.clientID.isEmpty ? nil : configuration
    }
}
#endif

protocol ExternalURLOpening: Sendable {
    func open(_ url: URL) -> Bool
}

struct WorkspaceExternalURLOpener: ExternalURLOpening {
    func open(_ url: URL) -> Bool {
        NSWorkspace.shared.open(url)
    }
}
