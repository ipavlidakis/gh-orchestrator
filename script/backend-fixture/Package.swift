// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "BackendFixtureServer",
    platforms: [.macOS(.v15)],
    dependencies: [.package(path: "Dependencies/GitHubCore")],
    targets: [
        .executableTarget(
            name: "BackendFixtureServer",
            dependencies: [.product(name: "GitHubCore", package: "GitHubCore")],
            path: "Tests/GHOrchestratorTests/Performance"
        )
    ]
)
