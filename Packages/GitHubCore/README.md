# GitHubCore

A standalone Swift library for GitHub accounts, repositories, pull requests, Actions, and releases. Create one `GitHubClient` and call its methods from your app or CLI.

## Add the package

The package requires Swift 6.0 or later and supports macOS 13 or later. This example assumes your CLI and the `gh-orchestrator` checkout are in sibling directories. Adjust the dependency path for your checkout.

```swift
// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "GitHubExample",
    platforms: [.macOS(.v13)],
    dependencies: [.package(path: "../gh-orchestrator/Packages/GitHubCore")],
    targets: [
        .executableTarget(
            name: "GitHubExample",
            dependencies: [.product(name: "GitHubCore", package: "GitHubCore")]
        )
    ]
)
```

## Read a pull request

Save this example as `Sources/GitHubExample/main.swift`. The example reads a token from the `GITHUB_TOKEN` environment variable. Your app can supply its own credential store.

```swift
import Foundation
import GitHubCore

struct EnvironmentCredentials: GitHubCredentialSource {
    func loadSession() throws -> GitHubSession? {
        guard let token = ProcessInfo.processInfo.environment["GITHUB_TOKEN"], !token.isEmpty else {
            return nil
        }
        return GitHubSession(accessToken: token, tokenType: "Bearer")
    }
}

guard let argument = CommandLine.arguments.dropFirst().first,
      let url = URL(string: argument),
      let address = PullRequestAddress(url: url, host: "github.com")
else {
    throw URLError(.badURL)
}

let client = GitHubClient(
    transport: URLSessionGitHubHTTPTransport(session: .shared),
    credentialSource: EnvironmentCredentials(),
    apiBaseURL: URL(string: "https://api.github.com")!,
    graphQLURL: URL(string: "https://api.github.com/graphql")!,
    now: { Date() }
)

let pullRequest = try await client.pullRequest(address)
print(pullRequest.title)
```

Run the example with a pull request URL that your token can access.

```sh
swift run GitHubExample https://github.com/OWNER/REPOSITORY/pull/42
```

## Common operations

| To | Call on `GitHubClient` |
|---|---|
| Discover repositories and pull requests | `listRepositories()`, `listPullRequestSnapshots(for:scope:queryLimits:)` |
| Read a pull request and its diff | `pullRequest(_:checksAfter:)`, `pullRequestDiff(_:after:)`, `pullRequestDiffPatches(_:page:)` |
| Post a comment or request review | `addPullRequestComment(pullRequestID:body:)`, `requestPullRequestReviewers(_:userIDs:)` |
| Read Actions workflows or retry a job | `listWorkflows(repository:)`, `rerunWorkflowJob(repository:jobID:)` |
| Read the latest public release | `latestPublicRelease(in:)` |

Keep one client across calls so Actions can reuse cached jobs for the current credentials. Public release reads work without a token. Use `PRSummary.id` as the GitHub node ID when posting a comment.

The app's legacy reference graph uses OAuth device sign-in. Supply your OAuth configuration to `startDeviceAuthorization` and `pollDeviceAuthorization`. Open the verification URL and present the user code. If a poll returns `.pending`, wait at least `nextInterval` seconds before polling again. On success, store the returned session in your credential source.

## Tests

Run `swift test` from this package directory. The tests use fixture responses.
