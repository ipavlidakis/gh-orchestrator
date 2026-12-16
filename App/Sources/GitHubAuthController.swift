import AppKit
import GHOrchestratorCore
import struct GHOrchestratorCore.OAuthAppConfiguration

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

#endif

protocol GitHubOAuthConfigurationProviding: Sendable {
    func configurationResolution() -> OAuthAppConfiguration.Resolution
}

struct BundleGitHubOAuthConfigurationProvider: GitHubOAuthConfigurationProviding {
    static let clientIDInfoKey = "GitHubOAuthClientID"
    static let clientIDEnvironmentKey = "GH_ORCHESTRATOR_GITHUB_CLIENT_ID"

    let bundle: Bundle
    let environment: [String: String]

    init(
        bundle: Bundle = .main,
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) {
        self.bundle = bundle
        self.environment = environment
    }

    func configurationResolution() -> OAuthAppConfiguration.Resolution {
        let environmentClientID = environment[Self.clientIDEnvironmentKey]
        let bundleClientID = bundle.object(forInfoDictionaryKey: Self.clientIDInfoKey) as? String

        return OAuthAppConfiguration.resolve(
            clientID: environmentClientID ?? bundleClientID
        )
    }
}

protocol ExternalURLOpening: Sendable {
    func open(_ url: URL) -> Bool
}

struct WorkspaceExternalURLOpener: ExternalURLOpening {
    func open(_ url: URL) -> Bool {
        NSWorkspace.shared.open(url)
    }
}
