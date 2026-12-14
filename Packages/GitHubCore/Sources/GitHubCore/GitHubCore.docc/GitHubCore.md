# ``GitHubCore``

Use typed, asynchronous GitHub operations from a Swift app or command-line tool.

## Overview

Create a ``GitHubClient`` with the transport, credential source, endpoints, and clock your application uses. The library handles GitHub requests and decodes responses. Your application opens the browser during sign-in and stores the session GitHub returns.

## Topics

### Client setup

- ``GitHubClient``
- ``GitHubHTTPTransport``
- ``URLSessionGitHubHTTPTransport``
- ``GitHubCredentialSource``
- ``GitHubRequestMetricsRecording``

### OAuth and accounts

- ``OAuthAppConfiguration``
- ``GitHubDeviceAuthorization``
- ``GitHubDeviceAuthorizationPollResult``
- ``GitHubSession``
- ``GitHubAuthenticatedUser``

### Repositories and releases

- ``GitHubRepository``
- ``GitHubRelease``
- ``GitHubReleaseAsset``

### Pull requests

- ``PullRequestAddress``
- ``PullRequestDetailService``
- ``GHPullRequestSnapshotService``
- ``PullRequestSnapshotQueryLimits``

### GitHub Actions

- ``ActionsWorkflowListService``
- ``ActionsWorkflowJobListService``
- ``ActionsJobRetryService``
- ``ActionsJobsEnrichmentService``
- ``ActionsInsightsService``
