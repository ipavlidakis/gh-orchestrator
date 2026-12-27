import Foundation
import GHOrchestratorCore
import GitHubCoreModels

@main
enum FrontendMain {
    @MainActor
    static func main() {
#if FRONTEND_RENDER_FIXTURE
        guard let directory = ProcessInfo.processInfo.environment["GHO_FRONTEND_FIXTURE_DIRECTORY"], directory.hasPrefix("/") else {
            fatalError("Set the isolated frontend fixture directory.")
        }
        let settings = URL(filePath: directory).appending(path: "settings.json")
        FrontendNotifications.current = FrontendNotifications(connection: nil, delivery: FixtureNotificationDelivery())
        if let target = ProcessInfo.processInfo.environment["GHO_FRONTEND_FIXTURE_NOTIFICATION_URL"],
           let url = URL(string: target) {
            FrontendNotifications.current?.routeFixtureClick(url)
        }
#if FRONTEND_LOOPBACK_FIXTURE
        LoopbackFrontendFixture.run(settings: settings)
#else
        settings.path.withCString { gh_macos_frontend_run(0, nil, $0) }
#endif
#else
        let configuration: GitHubCoreModels.OAuthAppConfiguration?
        switch BundleGitHubOAuthConfigurationProvider().configurationResolution() {
        case .configured(let supplied):
            configuration = .init(
                clientID: supplied.clientID, scopes: supplied.scopes,
                deviceCodeURL: supplied.deviceCodeURL, accessTokenURL: supplied.accessTokenURL
            )
        case .notConfigured:
            configuration = nil
        }

        let oauth = LegacyOAuthCredentialStore(KeychainGitHubCredentialStore())
        let credentials = AppGitHubCredentials(store: GitHubCLICredentialStore(oauth: oauth))
        let host = RustFrontendBackendHost.forLaunch(credentials: credentials, configuration: configuration)
        let handle = RustFrontendBackendABI.register(host)
        FrontendNotifications.current = FrontendNotifications(connection: host.connection)
        let settings = URL.applicationSupportDirectory.appending(path: "GHOrchestrator/settings.json")
        settings.path.withCString { gh_macos_frontend_run(handle, configuration?.clientID, $0) }
#endif
    }
}

@_cdecl("gh_macos_set_login")
func ghMacOSSetLogin(_ enabled: Bool) {
#if !FRONTEND_RENDER_FIXTURE
    MainActor.assumeIsolated {
        try? StartAtLoginController().setStartAtLoginEnabled(enabled)
    }
#endif
}
