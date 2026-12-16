import GitHubCoreModels
struct PullRequestSearchQuery {
    let limits: PullRequestSnapshotQueryLimits
    let scope: PullRequestScope
    let repositories: [GitHubRepository]

    var includesDashboardVerdict = false

    var document: String {
        """
        query($searchQuery: String!, $cursor: String) {
          search(query: $searchQuery, type: ISSUE, first: \(limits.searchResultLimit), after: $cursor) {
            issueCount
            pageInfo { hasNextPage endCursor }
            nodes {
              __typename
              ... on PullRequest {
                repository { nameWithOwner }
                number
                title
                url
                author {
                  login
                }
                isDraft
                createdAt
                updatedAt
                reviewDecision
                mergeable
                \(detailFields)
              }
            }
          }
        }
        """
    }

    private var detailFields: String {
        if includesDashboardVerdict {
            return "headRefOid commits(last: 1) { nodes { commit { oid statusCheckRollup { state } } } }"
        }
        return """
        \(limits.reviewThreadsFields)
        statusCheckRollup { state \(limits.checkContextsFields) }
        """
    }

    func variables(after cursor: String?) -> Variables {
        Variables(searchQuery: searchTerms, cursor: cursor)
    }

    private var searchTerms: String {
        let qualifiers: String
        switch scope {
        case .mine: qualifiers = "author:@me"
        case .reviewRequested: qualifiers = "review-requested:@me"
        case .all: qualifiers = repositories.map { "repo:\($0.fullName)" }.joined(separator: " ")
        }
        return "is:pr is:open \(qualifiers) archived:false sort:updated-desc"
    }

    struct Variables: Encodable, Sendable {
        let searchQuery: String
        let cursor: String?
    }
}

extension PullRequestSnapshotQueryLimits {
    var reviewThreadsFields: String {
        """
        reviewThreads(first: \(reviewThreadLimit)) {
          nodes {
            isResolved
            isOutdated
            path
            comments(last: \(reviewThreadCommentLimit)) {
              nodes {
                url
                bodyText
                createdAt
                author {
                  login
                  avatarUrl(size: 56)
                }
              }
            }
          }
        }
        """
    }

    var checkContextsFields: String {
        """
        contexts(first: \(checkContextLimit)) {
          nodes {
            __typename
            ... on CheckRun {
              name
              status
              conclusion
              detailsUrl
              completedAt
              checkSuite {
                app {
                  name
                  slug
                }
                workflowRun {
                  databaseId
                  url
                  workflow {
                    name
                  }
                }
              }
            }
            ... on StatusContext {
              context
              state
              targetUrl
              description
            }
          }
        }
        """
    }
}
