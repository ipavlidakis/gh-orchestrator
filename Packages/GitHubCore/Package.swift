// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GitHubCore",
    platforms: [.macOS(.v13)],
    products: [.library(name: "GitHubCore", targets: ["GitHubCore"])],
    targets: [
        .target(name: "GitHubCore"),
        .testTarget(
            name: "GitHubCoreTests",
            dependencies: ["GitHubCore"],
            resources: [.copy("Fixtures")]
        )
    ]
)
