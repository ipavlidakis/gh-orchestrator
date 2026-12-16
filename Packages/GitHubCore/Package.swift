// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GitHubCore",
    platforms: [.macOS(.v13)],
    products: [
        .library(name: "GitHubCore", targets: ["GitHubCore"]),
        .library(name: "GitHubCoreModels", targets: ["GitHubCoreModels"]),
        .library(name: "GitHubPublicReleases", targets: ["GitHubPublicReleases"])
    ],
    targets: [
        .target(name: "GitHubCoreModels"),
        .target(name: "GitHubCoreHTTP", dependencies: ["GitHubCoreModels"]),
        .target(name: "GitHubPublicReleases", dependencies: ["GitHubCoreModels", "GitHubCoreHTTP"]),
        .target(name: "GitHubCore", dependencies: ["GitHubCoreModels", "GitHubCoreHTTP"]),
        .testTarget(
            name: "GitHubCoreTests",
            dependencies: ["GitHubCore"],
            resources: [.copy("Fixtures")]
        )
    ]
)
