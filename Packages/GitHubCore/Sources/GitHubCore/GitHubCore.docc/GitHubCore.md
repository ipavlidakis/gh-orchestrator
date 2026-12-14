# ``GitHubCore``

Use typed, asynchronous GitHub operations from a Swift app or command-line tool.

## Overview

Create a ``GitHubClient`` with your transport, credential source, endpoints, and clock. Call GitHub operations directly on the client. Reuse the client across requests to reuse cached Actions job data.

Your app or CLI opens the browser during sign-in, schedules polls, and stores the session GitHub returns.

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
- ``GitHubClient/pullRequest(_:checksAfter:)``
- ``GitHubClient/pullRequestSummary(_:)``
- ``GitHubClient/pullRequestChecks(_:after:)``
- ``GitHubClient/invalidatePullRequestReads(_:resources:)``
- ``GitHubClient/listPullRequestSnapshots(for:scope:queryLimits:)``
- ``GitHubClient/pullRequestDiff(_:after:)``
- ``GitHubClient/addPullRequestComment(pullRequestID:body:)``
- ``PullRequestSnapshotQueryLimits``

### GitHub Actions

- ``GitHubClient/listWorkflows(repository:)``
- ``GitHubClient/listWorkflowJobNames(repository:workflow:runSampleLimit:)``
- ``GitHubClient/rerunWorkflowJob(repository:jobID:)``
- ``GitHubClient/loadActionsCheckDetails(for:target:)``
- ``GitHubClient/loadActionsJobLog(for:)``
- ``GitHubClient/rerunFailedActionsJobs(for:)``
- ``GitHubClient/enrichPullRequests(from:)``
- ``GitHubClient/loadActionsInsights(repository:workflow:jobName:period:maximumWorkflowRunCount:maximumJobPageCount:calendar:asOf:)``
- ``ActionsInsightsDashboard``
