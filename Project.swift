import Foundation
import ProjectDescription

let environment = ProcessInfo.processInfo.environment
let frontendLoopbackFixture = environment["TUIST_RUST_FRONTEND_LOOPBACK_FIXTURE"] == "1"
let appBundleID = frontendLoopbackFixture
    ? "com.ipavlidakis.GHOrchestrator.FrontendLoopbackFixture"
    : "com.ipavlidakis.GHOrchestrator"
let xpcServiceName = "GHOrchestratorXPC"
let xpcServiceBundleID = "\(appBundleID).Backend"
let deploymentTargets = DeploymentTargets.macOS("15.0")
let rustHostedFixtureDirectory = environment["TUIST_RUST_DASHBOARD_FIXTURE_DIR"]
let rustDevelopmentDirectory = environment["TUIST_RUST_DASHBOARD_DEV_DIR"]
let nativeProbe = environment["TUIST_BACKEND_NATIVE_PROBE"] == "1"
let rustBackendFixtureDirectory = environment["TUIST_RUST_BACKEND_FIXTURE_DIR"]
let rustBackendReleaseDirectory = environment["TUIST_RUST_BACKEND_RELEASE_DIR"]
let legacyReference = environment["TUIST_LEGACY_BACKEND_REFERENCE"] == "1"
    || rustHostedFixtureDirectory != nil || rustDevelopmentDirectory != nil
    || nativeProbe || rustBackendFixtureDirectory != nil
let admissionTests = environment["TUIST_RUST_BACKEND_ADMISSION_TESTS"] == "1"
let rustFrontend = frontendLoopbackFixture || (!legacyReference && !admissionTests)
let rustFrontendDirectory = environment["TUIST_RUST_FRONTEND_DIR"]
let frontendRenderFixture = environment["TUIST_RUST_FRONTEND_RENDER_FIXTURE"] == "1"
let frontendFixtureDriver = frontendRenderFixture || frontendLoopbackFixture
let gitHubOAuthClientID = frontendFixtureDriver ? "" : LocalGitHubOAuthConfiguration.clientID
precondition(!frontendLoopbackFixture || (rustBackendFixtureDirectory != nil && rustFrontendDirectory != nil
    && !frontendRenderFixture && !admissionTests && !nativeProbe
    && environment["TUIST_RUST_BACKEND_RUNTIME"] == "1"),
    "The signed loopback profile requires the isolated backend and frontend fixture archives.")
let frontendArchiveDirectory = rustFrontendDirectory ?? "$(DERIVED_FILE_DIR)/rust-frontend"
precondition(rustFrontendDirectory == nil || rustFrontend, "The frontend archive is used by the Rust app target.")
precondition(!frontendRenderFixture || (rustFrontend && rustFrontendDirectory != nil && rustBackendReleaseDirectory == nil),
    "The rendering fixture uses its own frontend archive and has no production backend.")
if let directory = rustFrontendDirectory {
    precondition(
        directory.hasPrefix("/") && FileManager.default.fileExists(atPath: directory + "/libgh_macos_frontend.a"),
        "Build the frontend archive before selecting an external archive directory."
    )
}
precondition(rustBackendReleaseDirectory == nil || !legacyReference, "Release requires the Rust-only production graph.")
precondition(!admissionTests || rustBackendReleaseDirectory != nil, "Signed admission tests require the production Rust archive.")
let productionFlags = legacyReference ? "" : " -DRUST_ONLY_BACKEND"
let admissionAppFlag = admissionTests ? " -DRUST_ADMISSION_TEST_APP" : ""
let proofSwiftFlag = legacyReference ? " $(GH_XPC_PROOF_SWIFT_FLAG)" : ""
let rustBackendDirectory = rustBackendReleaseDirectory ?? rustBackendFixtureDirectory
let rustNativeProbe = environment["TUIST_RUST_BACKEND_NATIVE_PROBE"] == "1"
let rustActionsWritesRollback = environment["TUIST_RUST_ACTIONS_WRITES_ROLLBACK"] == "1"
let rustBackendRuntime = !legacyReference || environment["TUIST_RUST_BACKEND_RUNTIME"] == "1"
precondition(
    !legacyReference || !rustBackendRuntime || (rustBackendDirectory != nil && !nativeProbe && !rustActionsWritesRollback),
    "The Rust runtime requires its bridge archive and a separate build from the native probe and rollback fixtures."
)
precondition(
    rustBackendReleaseDirectory == nil || (rustBackendFixtureDirectory == nil &&
        rustHostedFixtureDirectory == nil && rustDevelopmentDirectory == nil && !rustNativeProbe),
    "Generate the shipping Rust app without fixture profiles."
)
precondition(
    rustBackendFixtureDirectory == nil || (rustHostedFixtureDirectory == nil && rustDevelopmentDirectory == nil
        && (!nativeProbe || rustNativeProbe)),
    "The signed Rust backend fixture requires explicit combined native-probe generation."
)
precondition(
    !rustNativeProbe || (nativeProbe && rustBackendFixtureDirectory != nil && !rustActionsWritesRollback),
    "The combined native probe requires both fixture inputs and excludes the Actions rollback profile."
)
precondition(
    rustHostedFixtureDirectory == nil || (rustDevelopmentDirectory == nil && !nativeProbe),
    "Generate the hosted Rust fixture separately from the development app and native probe."
)
precondition(
    !rustActionsWritesRollback || rustBackendFixtureDirectory != nil,
    "The Actions writes rollback flag requires the signed Rust backend fixture."
)
let rustFixtureDirectory = rustDevelopmentDirectory ?? rustHostedFixtureDirectory
let developmentFlags =
    (rustFixtureDirectory == nil ? "" : " -DRUST_DASHBOARD_FIXTURE")
    + (rustHostedFixtureDirectory == nil ? "" : " -DRUST_DASHBOARD_HOSTED_FIXTURE")
    + (nativeProbe ? " -DBACKEND_NATIVE_PROBE" : "")
    + (rustNativeProbe ? " -DRUST_BACKEND_NATIVE_PROBE" : "")
let rustFixtureLinkSettings: SettingsDictionary = rustFixtureDirectory.map { directory in
    precondition(
        directory.hasPrefix("/") && FileManager.default.fileExists(
            atPath: directory + "/libgh_rust_dashboard_fixture.a"
        ),
        "Build the Rust fixture archive before generating the fixture project."
    )
    return [
        "LIBRARY_SEARCH_PATHS": .array(["$(inherited)", directory]),
        "OTHER_LDFLAGS": "$(inherited) -lgh_rust_dashboard_fixture",
        "SWIFT_OBJC_BRIDGING_HEADER": "$(SRCROOT)/XPC/RustDashboardFixture/DashboardFixture.h"
    ]
} ?? [:]
let rustBackendLinkSettings: SettingsDictionary = rustBackendDirectory.map { directory in
    precondition(
        directory.hasPrefix("/") && FileManager.default.fileExists(
            atPath: directory + "/libgh_rust_backend_bridge.a"
        ),
        "Build the Rust bridge archive before generating the project."
    )
    return [
        "LIBRARY_SEARCH_PATHS": .array(["$(inherited)", directory]),
        "OTHER_LDFLAGS": "$(inherited) -lgh_rust_backend_bridge",
        "SWIFT_OBJC_BRIDGING_HEADER": "$(SRCROOT)/XPC/RustBackendBridge/BackendBridge.h"
    ]
} ?? [:]
let rustBackendAppFlag = rustBackendFixtureDirectory == nil ? "" : " -DRUST_BACKEND_FIXTURE_APP"
let rustBackendServiceFlag = rustBackendDirectory == nil ? "" : " -DRUST_BACKEND_BRIDGE"
let rustBackendTestFlag = rustBackendFixtureDirectory == nil ? "" : " -DRUST_BACKEND_BRIDGE_TESTS"
let rustActionsWritesRollbackFlag = rustActionsWritesRollback ? " -DRUST_ACTIONS_WRITES_ROLLBACK_FIXTURE" : ""
let rustBackendRuntimeFlag = rustBackendRuntime ? " -DRUST_BACKEND_RUNTIME" : ""
let rustBackendReleaseFlag = rustBackendReleaseDirectory == nil ? "" : " -DRUST_BACKEND_RELEASE"
let rustParitySources: [SourceFileGlob] = rustHostedFixtureDirectory == nil ? [] : [
    "XPC/Service/RustDashboardFixture.swift",
    "Packages/GitHubCore/Tests/GitHubCoreTests/PullRequests/DashboardParity*.swift",
    "Packages/GitHubCore/Tests/GitHubCoreTests/Actions/SwitchingActionsCredentials.swift"
]
let signingConfigurations: [Configuration] = [
    .debug(
        name: "Debug",
        settings: [
            "CODE_SIGN_IDENTITY": "Apple Development",
            "CODE_SIGN_STYLE": "Automatic",
            "DEVELOPMENT_TEAM": "UBW6JB7T2F"
        ]
    ),
    .release(
        name: "Release",
        settings: [
            "ENABLE_HARDENED_RUNTIME": "YES"
        ]
    )
]

private enum LocalGitHubOAuthConfiguration {
    private static let localConfigURL = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        .appendingPathComponent("Config", isDirectory: true)
        .appendingPathComponent("GitHubOAuth.local.json", isDirectory: false)

    static let clientID: String = {
        if let localClientID = readPayload(from: localConfigURL)?.clientID {
            return localClientID
        }

        return ProcessInfo.processInfo.environment["TUIST_GH_ORCHESTRATOR_GITHUB_CLIENT_ID"]
            ?? ProcessInfo.processInfo.environment["GH_ORCHESTRATOR_GITHUB_CLIENT_ID"] ?? ""
    }()

    private static func readPayload(from url: URL) -> Payload? {
        guard
            let data = try? Data(contentsOf: url),
            let payload = try? JSONDecoder().decode(Payload.self, from: data)
        else {
            return nil
        }

        return Payload(
            clientID: payload.clientID.trimmingCharacters(in: .whitespacesAndNewlines)
        )
    }

    private struct Payload: Decodable {
        let clientID: String
    }
}

// Production membership is shared by the app and service only at the typed protocol boundary.
let protocolSources: [SourceFileGlob] = [
    "XPC/Shared/BackendProtocol/BackendXPCActionsFeature.swift",
    "XPC/Shared/BackendProtocol/BackendXPCChannel.swift",
    "XPC/Shared/BackendProtocol/BackendXPCClient.swift",
    "XPC/Shared/BackendProtocol/BackendXPCConfiguration.swift",
    "XPC/Shared/BackendProtocol/BackendXPCDashboardFeature.swift",
    "XPC/Shared/BackendProtocol/BackendXPCDiagnostic.swift",
    "XPC/Shared/BackendProtocol/BackendXPCFailure+LocalizedError.swift",
    "XPC/Shared/BackendProtocol/BackendXPCFeatures.swift",
    "XPC/Shared/BackendProtocol/BackendXPCMachConnection.swift",
    "XPC/Shared/BackendProtocol/BackendXPCMessage.swift",
    "XPC/Shared/BackendProtocol/BackendXPCReadTransfer.swift",
    "XPC/Shared/BackendProtocol/BackendXPCReplay.swift",
    "XPC/Shared/BackendProtocol/BackendXPCRustDashboard.swift",
    "XPC/Shared/BackendProtocol/BackendXPCRustOAuth.swift",
    "XPC/Shared/BackendProtocol/BackendXPCSeal.swift",
    "XPC/Shared/BackendProtocol/BackendXPCServiceWire.swift",
    "XPC/Shared/BackendProtocol/BackendXPCSettingsFeature.swift",
    "XPC/Shared/BackendProtocol/BackendXPCStateValues.swift",
    "XPC/Shared/BackendProtocol/BackendXPCSubscriptionClient.swift",
    "XPC/Shared/BackendProtocol/BackendXPCViewerCheckPage.swift",
    "XPC/Shared/BackendProtocol/BackendXPCViewerFailure.swift",
    "XPC/Shared/BackendProtocol/BackendXPCViewerPatchPage.swift",
    "XPC/Shared/BackendProtocol/BackendXPCViewerRead.swift",
    "XPC/Shared/BackendProtocol/BackendXPCViewerWrite.swift",
    "XPC/Shared/BackendProtocol/PRCommentConfirmation.swift",
    "XPC/Shared/XPCPeerIdentity.swift",
    "XPC/Shared/SessionControl/RustBackendHTTPRoute.swift",
    "XPC/Shared/SessionControl/XPCPrivateSessionControl.swift",
    "XPC/Shared/SessionControl/XPCSessionControlError.swift",
    "XPC/Shared/SessionControl/XPCSessionMaterial.swift"
]
let admissionAppSources: [SourceFileGlob] = [
    "App/Sources/ActionsChecks/**",
    "App/Sources/MenuBar/**",
    "App/Sources/MenuCommands/**",
    "App/Sources/Notifications/**",
    "App/Sources/PRViewer/**",
    "App/Sources/Settings/**",
    "App/Sources/Updates/**",
    "App/Sources/AppController.swift",
    "App/Sources/AppMetadata.swift",
    "App/Sources/ApplicationIconController.swift",
    "App/Sources/DockIconVisibilityController.swift",
    "App/Sources/GHOrchestratorApp.swift",
    "App/Sources/GitHubAuthController.swift",
    "App/Sources/GitHubRequestLogModel.swift",
    "App/Sources/MenuBarPlaceholderView.swift",
    "App/Sources/ObservedRepository+GitHubCore.swift",
    "App/Sources/SettingsPlaceholderView.swift",
    "App/Sources/StartAtLoginController.swift",
    "App/Sources/Backend/Actions/BackendXPCActionsProvider.swift",
    "App/Sources/Backend/AppGitHubCredentials.swift",
    "App/Sources/Backend/BackendXPCDiagnosticsDriver.swift",
    "App/Sources/Backend/BackendXPCFrontend.swift",
    "App/Sources/Backend/BackendXPCSettingsChanges.swift",
    "App/Sources/Backend/Dashboard/BackendXPCDashboardDetails.swift",
    "App/Sources/Backend/Dashboard/BackendXPCDashboardDriver.swift",
    "App/Sources/Backend/Dashboard/BackendXPCDashboardProjection.swift",
    "App/Sources/Backend/Dashboard/DashboardDetailLoading.swift",
    "App/Sources/Backend/Dashboard/DashboardRefreshDriving.swift",
    "App/Sources/Backend/Dashboard/DashboardRefreshUpdate.swift",
    "App/Sources/Backend/Notifications/BackendXPCNotificationDriver.swift",
    "App/Sources/Backend/Notifications/RepositoryNotificationDriving.swift",
    "App/Sources/Backend/Notifications/RepositoryNotificationSubscription.swift",
    "App/Sources/Backend/PullRequests/BackendXPCViewerAdapter.swift",
    "App/Sources/Backend/PullRequests/PRCommentConfirmation+Matching.swift",
    "App/Sources/Backend/PullRequests/PullRequestActionsRevision.swift",
    "App/Sources/Backend/PullRequests/PullRequestDetailLoading.swift",
    "App/Sources/Backend/PullRequests/PullRequestDiffLoading.swift",
    "App/Sources/Backend/PullRequests/PullRequestDiffRevisionChanged.swift",
    "App/Sources/Backend/PullRequests/PullRequestLifecycleEditing.swift",
    "App/Sources/Backend/PullRequests/PullRequestReviewPending.swift",
    "App/Sources/Backend/PullRequests/PullRequestReviewSubmitting.swift",
    "App/Sources/Backend/PullRequests/PullRequestViewerCheckPage.swift",
    "App/Sources/Backend/RustFrontendBridge/RustFrontendBackendABI.swift",
    "App/Sources/Backend/RustFrontendBridge/RustFrontendBackendHost.swift",
    "App/Sources/Backend/RustFrontendBridge/RustFrontendBackendMessage.swift",
    "App/Sources/Backend/RustFrontendBridge/RustFrontendBackendOperations.swift",
    "App/Sources/Backend/RustFrontendBridge/RustFrontendBackendScope.swift",
    "App/Sources/Backend/RustGitHubAuthController.swift",
    "App/Sources/Backend/RustOAuthAuthorization.swift",
    "App/Sources/Backend/SessionControl/LegacyOAuthCredentialStore.swift",
    "App/Sources/Backend/SessionControl/ProvisionalOAuthCredentialStore.swift",
    "App/Sources/Backend/SessionControl/XPCBackendConnection.swift",
    "App/Sources/Backend/SessionControl/XPCBackendRequestScope.swift",
    "App/Sources/Backend/SessionControl/XPCBackendRequesting.swift",
    "App/Sources/Backend/SessionControl/XPCSessionBroker.swift",
    "App/Sources/Backend/SessionControl/XPCVerifiedSessionConnection.swift",
    "App/Sources/Backend/Settings/BackendXPCSettingsAdapter.swift"
]
let rustFrontendAppSources: [SourceFileGlob] = [
    "App/RustFrontend/Mac/**",
    "App/Sources/StartAtLoginController.swift",
    "App/Sources/Backend/AppGitHubCredentials.swift",
    "App/Sources/Backend/RustFrontendBridge/*.swift",
    "App/Sources/Backend/RustOAuthAuthorization.swift",
    "App/Sources/Backend/SessionControl/LegacyOAuthCredentialStore.swift",
    "App/Sources/Backend/SessionControl/ProvisionalOAuthCredentialStore.swift",
    "App/Sources/Backend/SessionControl/XPCBackendConnection.swift",
    "App/Sources/Backend/SessionControl/XPCBackendRequestScope.swift",
    "App/Sources/Backend/SessionControl/XPCBackendRequesting.swift",
    "App/Sources/Backend/SessionControl/XPCSessionBroker.swift",
    "App/Sources/Backend/SessionControl/XPCVerifiedSessionConnection.swift",
    "App/Sources/Backend/Notifications/RepositoryNotificationSubscription.swift",
    "App/Sources/ObservedRepository+GitHubCore.swift"
]
let rustFrontendEntrySources: [SourceFileGlob] = frontendLoopbackFixture ? [
    "Tests/RustFrontendLoopback/LoopbackFrontendFixture.swift",
    "XPC/Shared/BackendProtocol/BackendXPCDashboardEngine.swift"
] : ["App/Sources/GitHubAuthController.swift"]
let rustFrontendLinkSettings: SettingsDictionary = rustFrontend ? [
    "SWIFT_OBJC_BRIDGING_HEADER": "$(SRCROOT)/App/RustFrontend/Mac/FrontendPlatform.h",
    "LIBRARY_SEARCH_PATHS": .array(["$(inherited)", frontendArchiveDirectory]),
    "OTHER_LDFLAGS": "$(inherited) -lgh_macos_frontend -liconv -framework ApplicationServices -framework CoreVideo -framework Carbon -framework CoreText -framework Security -framework UserNotifications -framework QuartzCore -framework CoreGraphics -framework UniformTypeIdentifiers -framework Metal",
    "ENABLE_USER_SCRIPT_SANDBOXING": "NO",
    "CLANG_ENABLE_OBJC_ARC": "YES",
    "GCC_PREPROCESSOR_DEFINITIONS": .string("$(inherited)"
        + (frontendFixtureDriver ? " FRONTEND_RENDER_FIXTURE=1" : "")
        + (frontendLoopbackFixture ? " FRONTEND_LOOPBACK_FIXTURE=1" : ""))
] : [:]
let productionServiceSources: [SourceFileGlob] = [
    "XPC/Shared/SessionControl/XPCServiceSession.swift",
    "XPC/Shared/BackendProtocol/BackendXPCServiceConnection.swift",
    "XPC/Shared/BackendProtocol/BackendXPCSessionContext.swift",
    "XPC/Shared/BackendProtocol/BackendXPCState.swift",
    "XPC/Service/main.swift",
    "XPC/Service/BackendXPCListener.swift",
    "XPC/Service/BackendXPCEndpoint.swift",
    "XPC/Service/BackendXPCViewerPatchTransfers.swift",
    "XPC/Service/RustBackendActionsCodec.swift",
    "XPC/Service/RustBackendActionsLogCodec.swift",
    "XPC/Service/RustBackendActionsWriteCodec.swift",
    "XPC/Service/RustBackendDashboardCodec.swift",
    "XPC/Service/RustBackendDashboardDetailsCodec.swift",
    "XPC/Service/RustBackendHTTP.swift",
    "XPC/Service/RustBackendRuntime.swift",
    "XPC/Service/RustBackendSchedulerCodec.swift",
    "XPC/Service/RustBackendSettingsCodec.swift",
    "XPC/Service/RustBackendViewerConversationCodec.swift",
    "XPC/Service/RustBackendViewerFilesCodec.swift",
    "XPC/Service/RustBackendViewerWriteCodec.swift",
    "XPC/Service/RustOAuthTransport.swift",
    "App/Sources/Backend/PullRequests/PRCommentConfirmation+Matching.swift",
    "App/Sources/Backend/Notifications/RepositoryNotificationSubscription.swift",
    "App/Sources/ObservedRepository+GitHubCore.swift"
]
let modelDependencies: [TargetDependency] = [
    .package(product: "GHOrchestratorCore"),
    .package(product: legacyReference ? "GitHubCore" : "GitHubCoreModels")
]

let project = Project(
    name: "GHOrchestrator",
    organizationName: "ipavlidakis",
    packages: [
        .local(path: "Packages/GHOrchestratorCore"),
        .local(path: "Packages/GitHubCore")
    ],
    targets: [
        .target(
            name: "GHOrchestrator",
            destinations: [.mac],
            product: .app,
            bundleId: frontendRenderFixture ? "\(appBundleID).FrontendRenderFixture" : appBundleID,
            deploymentTargets: deploymentTargets,
            infoPlist: .dictionary([
                "CFBundleDevelopmentRegion": "$(DEVELOPMENT_LANGUAGE)",
                "CFBundleExecutable": "$(EXECUTABLE_NAME)",
                "CFBundleIconFile": "",
                "CFBundleIconName": "AppIcon",
                "CFBundleIdentifier": "$(PRODUCT_BUNDLE_IDENTIFIER)",
                "CFBundleInfoDictionaryVersion": "6.0",
                "CFBundleName": "$(PRODUCT_NAME)",
                "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": "$(MARKETING_VERSION)",
                "CFBundleVersion": "$(CURRENT_PROJECT_VERSION)",
                "GitHubOAuthClientID": .string(gitHubOAuthClientID),
                "LSMinimumSystemVersion": "$(MACOSX_DEPLOYMENT_TARGET)",
                "LSUIElement": true,
                "NSHumanReadableCopyright": "Copyright ©. All rights reserved.",
                "NSPrincipalClass": "NSApplication",
                "XPCPeerBundleIdentifier": .string(xpcServiceBundleID),
                "XPCSigningTeamIdentifier": "$(DEVELOPMENT_TEAM)"
            ].merging(legacyReference ? [
                "BackendNativeProbe": .boolean(nativeProbe),
                "BackendRustNativeProbe": .boolean(rustNativeProbe),
                "XPCTransportProof": "$(GH_XPC_PROOF_SWIFT_FLAG)"
            ] : [:]) { _, reference in reference }),
            sources: .sourceFilesList(globs: rustFrontend ? rustFrontendAppSources + rustFrontendEntrySources + protocolSources : legacyReference ? [
                .glob("App/Sources/**", excluding: ["App/Sources/Backend/RustGitHubAuthController.swift"]), "XPC/Shared/**", "Tests/XPCTransportProof/**",
                .glob("XPC/Service/BackendXPC*.swift", excluding: ["XPC/Service/BackendXPCListener.swift"])
            ] : admissionAppSources + ["Tests/RustAdmission/AppHost.swift"] + protocolSources),
            resources: ["App/Resources/**"],
            scripts: rustFrontend && rustFrontendDirectory == nil ? [
                .pre(
                    script: #""$SRCROOT/script/build_rust_frontend.sh" "$DERIVED_FILE_DIR/rust-frontend" "$CONFIGURATION" $ARCHS"#,
                    name: "Build Rust frontend",
                    basedOnDependencyAnalysis: false
                )
            ] : [],
            dependencies: modelDependencies + (rustFrontend ? [] : [.package(product: "GitHubPublicReleases")])
                + [.target(name: xpcServiceName)],
            settings: .settings(
                base: [
                    "ASSETCATALOG_COMPILER_APPICON_NAME": "AppIcon",
                    "CURRENT_PROJECT_VERSION": "1",
                    "MARKETING_VERSION": "1.0.0",
                    "GH_XPC_PROOF_SWIFT_FLAG": "",
                    "OTHER_SWIFT_FLAGS": .string(
                        "$(inherited)" + proofSwiftFlag + developmentFlags + rustBackendAppFlag + productionFlags + admissionAppFlag
                            + rustActionsWritesRollbackFlag + rustBackendRuntimeFlag + rustBackendReleaseFlag
                            + (frontendFixtureDriver ? " -DFRONTEND_RENDER_FIXTURE" : "")
                            + (frontendLoopbackFixture ? " -DFRONTEND_LOOPBACK_FIXTURE" : "")
                    )
                ].merging(rustFrontendLinkSettings) { _, frontend in frontend },
                configurations: signingConfigurations
            )
        ),
        .target(
            name: xpcServiceName,
            destinations: [.mac],
            product: .xpc,
            bundleId: xpcServiceBundleID,
            deploymentTargets: deploymentTargets,
            infoPlist: .extendingDefault(with: [
                "CFBundleShortVersionString": "$(MARKETING_VERSION)",
                "CFBundleVersion": "$(CURRENT_PROJECT_VERSION)",
                "XPCPeerBundleIdentifier": .string(appBundleID),
                "XPCSigningTeamIdentifier": "$(DEVELOPMENT_TEAM)",
                "XPCService": ["ServiceType": "Application"]
            ]),
            sources: .sourceFilesList(globs: legacyReference ? [
                "XPC/Service/**", "XPC/Shared/**",
                "App/Sources/ActionsChecks/ActionsCheckProviding.swift",
                "App/Sources/Backend/Notifications/RepositoryNotificationDataSource.swift",
                "App/Sources/Backend/Notifications/RepositoryNotificationSubscription.swift",
                "App/Sources/Backend/PullRequests/PRCommentConfirmation+Matching.swift",
                "App/Sources/Backend/PullRequests/PullRequest*.swift",
                "App/Sources/Backend/Settings/GitHubCoreSettingsService.swift",
                "App/Sources/ObservedRepository+GitHubCore.swift"
            ] : productionServiceSources + protocolSources),
            dependencies: modelDependencies,
            settings: .settings(
                base: [
                    "CURRENT_PROJECT_VERSION": "1",
                    "MARKETING_VERSION": "1.0.0",
                    "GH_XPC_PROOF_SWIFT_FLAG": "",
                    "LD_RUNPATH_SEARCH_PATHS": "$(inherited) @executable_path/../Frameworks",
                    "OTHER_SWIFT_FLAGS": .string(
                        "$(inherited)" + proofSwiftFlag + developmentFlags + rustBackendServiceFlag + productionFlags
                            + rustActionsWritesRollbackFlag + rustBackendRuntimeFlag + rustBackendReleaseFlag
                    ),
                    "SKIP_INSTALL": "YES"
                ].merging(rustFixtureLinkSettings) { _, fixture in fixture }
                    .merging(rustBackendLinkSettings) { _, bridge in bridge },
                configurations: signingConfigurations
            )
        )
    ] + ((legacyReference && !frontendLoopbackFixture) || admissionTests ? [
        .target(
            name: "GHOrchestratorTests",
            destinations: [.mac],
            product: .unitTests,
            bundleId: "com.ipavlidakis.GHOrchestratorTests",
            deploymentTargets: deploymentTargets,
            infoPlist: .default,
            sources: .sourceFilesList(globs: legacyReference
                ? ["Tests/GHOrchestratorTests/**"] + rustParitySources
                : ["Tests/RustAdmission/*Tests.swift"]),
            resources: [],
            dependencies: [.target(name: "GHOrchestrator"), .package(product: "GitHubPublicReleases")] + modelDependencies,
            settings: rustHostedFixtureDirectory.map { _ in
                .settings(base: rustFixtureLinkSettings.merging([
                    "OTHER_SWIFT_FLAGS": .string("$(inherited)" + developmentFlags)
                ]) { _, fixture in fixture })
            } ?? rustBackendDirectory.map { _ in
                .settings(base: ["OTHER_SWIFT_FLAGS": .string(
                    "$(inherited)" + rustBackendTestFlag + rustActionsWritesRollbackFlag
                        + rustBackendRuntimeFlag + rustBackendReleaseFlag
                )])
            }
        )
    ] : [])
)
