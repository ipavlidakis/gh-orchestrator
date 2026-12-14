# GitHubCore

A standalone SwiftPM library for the GitHub operations used by GH Orchestrator. Build it with `swift test --package-path Packages/GitHubCore`. A separate Swift package can add this directory as a local dependency and import the `GitHubCore` product.

Construct a `GitHubClient` with an HTTP transport, a credential source, a clock, and the REST and GraphQL endpoints. Supply OAuth client settings and token endpoints when starting or polling device authorization. The caller opens the browser and saves the returned session.

The client provides typed account, repository, and public release operations. Release assets include their download URLs. The caller selects an asset and performs installation.

GH Orchestrator continues to use its existing integration during the extraction. The new library has no dependency on the app or its existing package.
