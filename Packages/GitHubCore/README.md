# GitHubCore

A standalone SwiftPM library for the GitHub operations used by GH Orchestrator. Build it with `swift test --package-path Packages/GitHubCore`. A separate Swift package can add this directory as a local dependency and import the `GitHubCore` product.

## Quick start

Create one `GitHubClient` with your transport, credential source, endpoints, and clock. Call operations directly on the client.

```swift
import Foundation
import GitHubCore

func makeClient(credentials: any GitHubCredentialSource) -> GitHubClient {
    GitHubClient(
        transport: URLSessionGitHubHTTPTransport(session: .shared),
        credentialSource: credentials,
        apiBaseURL: URL(string: "https://api.github.com")!,
        graphQLURL: URL(string: "https://api.github.com/graphql")!,
        now: { Date() }
    )
}

func printOverview(client: GitHubClient, address: PullRequestAddress) async throws {
    let pullRequest = try await client.pullRequest(address)
    let workflows = try await client.listWorkflows(repository: address.repository)
    print(pullRequest.title)
    print(workflows.map(\.name))
}
```

Reuse the client to reuse cached Actions job data. The caches separate sessions by their supplied credentials.

- Use `listRepositories()` and `listPullRequestSnapshots(for:scope:queryLimits:)` to discover repositories and pull requests.
- Use `pullRequest(_:checksAfter:)` to read a pull request. The client also loads diffs, posts comments, and requests reviewers.
- Use `listWorkflows(repository:)` to discover workflows. The client also lists job names, runs Insights reports, and retries jobs.
- Use `latestPublicRelease(in:)` for release metadata and asset URLs. The caller selects an asset and performs installation.

Supply OAuth settings to the device sign-in methods. The caller opens the browser, schedules polls, and saves the returned session.
