import Foundation
import ProjectDescription

let gitHubOAuthClientID = LocalGitHubOAuthConfiguration.clientID
let appBundleID = "com.ipavlidakis.GHOrchestrator"
let xpcServiceName = "GHOrchestratorXPC"
let xpcServiceBundleID = "\(appBundleID).Backend"
let deploymentTargets = DeploymentTargets.macOS("15.0")
let environment = ProcessInfo.processInfo.environment
let rustHostedFixtureDirectory = environment["TUIST_RUST_DASHBOARD_FIXTURE_DIR"]
let rustDevelopmentDirectory = environment["TUIST_RUST_DASHBOARD_DEV_DIR"]
let nativeProbe = environment["TUIST_BACKEND_NATIVE_PROBE"] == "1"
let rustBackendFixtureDirectory = environment["TUIST_RUST_BACKEND_FIXTURE_DIR"]
let rustBackendReleaseDirectory = environment["TUIST_RUST_BACKEND_RELEASE_DIR"]
let rustBackendDirectory = rustBackendReleaseDirectory ?? rustBackendFixtureDirectory
let rustNativeProbe = environment["TUIST_RUST_BACKEND_NATIVE_PROBE"] == "1"
let rustActionsWritesRollback = environment["TUIST_RUST_ACTIONS_WRITES_ROLLBACK"] == "1"
let rustBackendRuntime = rustBackendReleaseDirectory != nil || environment["TUIST_RUST_BACKEND_RUNTIME"] == "1"
precondition(
    !rustBackendRuntime || (rustBackendDirectory != nil && !nativeProbe && !rustActionsWritesRollback),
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
            bundleId: appBundleID,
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
                "BackendNativeProbe": .boolean(nativeProbe),
                "BackendRustNativeProbe": .boolean(rustNativeProbe),
                "NSHumanReadableCopyright": "Copyright ©. All rights reserved.",
                "NSPrincipalClass": "NSApplication",
                "XPCPeerBundleIdentifier": .string(xpcServiceBundleID),
                "XPCSigningTeamIdentifier": "$(DEVELOPMENT_TEAM)",
                "XPCTransportProof": "$(GH_XPC_PROOF_SWIFT_FLAG)"
            ]),
            sources: [
                "App/Sources/**", "XPC/Shared/**", "Tests/XPCTransportProof/**",
                .glob("XPC/Service/BackendXPC*.swift", excluding: ["XPC/Service/BackendXPCListener.swift"])
            ],
            resources: ["App/Resources/**"],
            dependencies: [
                .package(product: "GHOrchestratorCore"),
                .package(product: "GitHubCore"),
                .target(name: xpcServiceName)
            ],
            settings: .settings(
                base: [
                    "ASSETCATALOG_COMPILER_APPICON_NAME": "AppIcon",
                    "CURRENT_PROJECT_VERSION": "1",
                    "MARKETING_VERSION": "1.0.0",
                    "GH_XPC_PROOF_SWIFT_FLAG": "",
                    "OTHER_SWIFT_FLAGS": .string(
                        "$(inherited) $(GH_XPC_PROOF_SWIFT_FLAG)" + developmentFlags + rustBackendAppFlag
                            + rustActionsWritesRollbackFlag + rustBackendRuntimeFlag + rustBackendReleaseFlag
                    )
                ],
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
            sources: [
                "XPC/Service/**", "XPC/Shared/**",
                "App/Sources/ActionsChecks/ActionsCheckProviding.swift",
                "App/Sources/Backend/Notifications/RepositoryNotificationDataSource.swift",
                "App/Sources/Backend/Notifications/RepositoryNotificationSubscription.swift",
                "App/Sources/Backend/PullRequests/PRCommentConfirmation+Matching.swift",
                "App/Sources/Backend/PullRequests/PullRequest*.swift",
                "App/Sources/Backend/Settings/GitHubCoreSettingsService.swift",
                "App/Sources/ObservedRepository+GitHubCore.swift"
            ],
            dependencies: [.package(product: "GitHubCore"), .package(product: "GHOrchestratorCore")],
            settings: .settings(
                base: [
                    "CURRENT_PROJECT_VERSION": "1",
                    "MARKETING_VERSION": "1.0.0",
                    "GH_XPC_PROOF_SWIFT_FLAG": "",
                    "LD_RUNPATH_SEARCH_PATHS": "$(inherited) @executable_path/../Frameworks",
                    "OTHER_SWIFT_FLAGS": .string(
                        "$(inherited) $(GH_XPC_PROOF_SWIFT_FLAG)" + developmentFlags + rustBackendServiceFlag
                            + rustActionsWritesRollbackFlag + rustBackendRuntimeFlag + rustBackendReleaseFlag
                    ),
                    "SKIP_INSTALL": "YES"
                ].merging(rustFixtureLinkSettings) { _, fixture in fixture }
                    .merging(rustBackendLinkSettings) { _, bridge in bridge },
                configurations: signingConfigurations
            )
        ),
        .target(
            name: "GHOrchestratorTests",
            destinations: [.mac],
            product: .unitTests,
            bundleId: "com.ipavlidakis.GHOrchestratorTests",
            deploymentTargets: deploymentTargets,
            infoPlist: .default,
            sources: .sourceFilesList(globs: ["Tests/GHOrchestratorTests/**"] + rustParitySources),
            resources: [],
            dependencies: [
                .target(name: "GHOrchestrator"),
                .package(product: "GHOrchestratorCore"),
                .package(product: "GitHubCore")
            ],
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
    ]
)
